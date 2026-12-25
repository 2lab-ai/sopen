//! The `sopen` binary on local targets: no ssh, no network. Cache, state and config go to a temp
//! dir; `--target` runs a fake `ssh`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "../src/testutil/signals.rs"]
mod signals;
#[path = "../src/testutil/stub.rs"]
mod stub;
use signals::default_signals;
use stub::write_stub;

/// The binary with cache, state and config under `home`, and nothing from the caller's
/// environment that would forward the run (a default target) or change it (a receipt hook, a
/// signal the caller ignores: [`default_signals`]).
fn sopen_command(home: &Path) -> Command {
    isolated(Command::new(env!("CARGO_BIN_EXE_sopen")), home)
}

/// [`sopen_command`]'s environment on any `cmd`: a script whose own children are sopen (a
/// stand-in `$EDITOR` caller) gives them the same.
fn isolated(mut cmd: Command, home: &Path) -> Command {
    cmd.env("SOPEN_CACHE_DIR", home.join("cache"))
        .env("SOPEN_STATE_DIR", home.join("state"))
        .env("SOPEN_CONFIG", home.join("config.toml"))
        .env("SOPEN_CODE", "")
        .env("VSCODE_EXTENSIONS", home.join("vscode-extensions"))
        // Never ask a real KWin (a test run inside a KDE session) to move a window.
        .env("SOPEN_RAISE", "0")
        .env_remove("SOPEN_TARGET")
        // A test run under a terminal editor sopen started (12 §11's re-entry guard).
        .env_remove(sopen::zed::IN_TERMINAL_EDITOR);
    // What `sopen --tui` picks pictures by (10 §8): not the terminal the tests run in.
    for key in ["SOPEN_PICTURES", "TERM_PROGRAM", "TMUX", "HC_TERMINAL_ID"] {
        cmd.env_remove(key);
    }
    // …and what it takes the screen for (10 §8, X7-screen): not how the tests were started.
    for key in ["SOPEN_SCREEN", "SSH_CONNECTION", "SSH_TTY"] {
        cmd.env_remove(key);
    }
    for key in sopen::forward::FORWARDED_ENV {
        cmd.env_remove(key);
    }
    // A test run inside a `sopen B` session (16 §4): its opens would go to the session's A.
    for key in [
        origin_proto::session::SOCK_ENV,
        origin_proto::session::LABEL_ENV,
    ] {
        cmd.env_remove(key);
    }
    default_signals(&mut cmd, &SENT);
    cmd
}

/// SS-real (16 §4): this sopen as B's real sopen inside a `sopen B` session.
#[path = "cli/ss_real.rs"]
mod ss_real;

/// NET-core and NET-view (19 §6): the lists, a viewer and the preview of a lost link, over a real
/// sshd behind a proxy.
#[path = "cli/net.rs"]
mod net;

/// F-hangup-spin: a terminal that is gone always ends the TUI.
#[path = "cli/hang_up.rs"]
mod hang_up;

/// The signals a test sends sopen to stop it. A test runner started in the background of a
/// non-interactive shell ignores SIGINT and hands that on, and sopen keeps it ignored
/// (`gui::binary::interrupt`, `forward::signals`): the five tests that send sopen a Ctrl-C each
/// waited out its guard, together (F-timing) — so every sopen starts with their defaults
/// ([`default_signals`]).
const SENT: [libc::c_int; 2] = [libc::SIGINT, libc::SIGTERM];

/// How long a run that should end by itself may take — its exit and the end of its output
/// together — before the test gives up on it.
const RUN_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// How long a wait for an event — a run's end after its signal, its first line, a stand-in's
/// record, a pid gone — may take before the test gives up on it: a ceiling for a hang only, never
/// what a test checks (F-timing: bound the work, not the wall clock). A stand-in whose end the
/// test would take for sopen's doing outlives it.
const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(60);

/// A child that is killed and reaped when this goes, whatever way the test leaves (a panic
/// included), unless its exit was already seen.
struct Reaped(Option<std::process::Child>);

impl Drop for Reaped {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Everything `pipe` gives until its end, sent when the end comes. A pipe some descendant
/// keeps open never ends: then nothing is sent, and the receiver's deadline says so.
fn collected(
    pipe: Option<impl std::io::Read + Send + 'static>,
) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = tx.send(bytes);
    });
    rx
}

/// Runs sopen to its end and returns what it printed ([`finished`]).
fn sopen(home: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = sopen_command(home);
    cmd.args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    finished(cmd, &format!("sopen {args:?}"))
}

/// Runs `cmd` (no input) to its end and returns what it printed. One deadline, [`RUN_LIMIT`],
/// covers the child's exit and the end of both its outputs: a run that is still there, or whose
/// output never ends (a descendant holding a pipe open), fails the test within it instead of
/// hanging the suite. The child is under a kill-and-reap guard from the moment it is spawned.
fn finished(mut cmd: Command, what: &str) -> Output {
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut guard = Reaped(Some(cmd.spawn().unwrap()));
    let child = guard.0.as_mut().unwrap();
    // Both pipes are read while it runs, so a run that prints a lot is never stuck on a full
    // pipe.
    let stdout = collected(child.stdout.take());
    let stderr = collected(child.stderr.take());
    let deadline = std::time::Instant::now() + RUN_LIMIT;
    let status = loop {
        if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what} did not end within {RUN_LIMIT:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    // Exited and reaped: nothing is left for the guard to kill.
    guard.0 = None;
    let until_end = |rx: std::sync::mpsc::Receiver<Vec<u8>>, pipe: &str| {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        rx.recv_timeout(left).unwrap_or_else(|_| {
            panic!("{what} exited, but its {pipe} did not end within {RUN_LIMIT:?}")
        })
    };
    Output {
        status,
        stdout: until_end(stdout, "stdout"),
        stderr: until_end(stderr, "stderr"),
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn version_line() {
    let tmp = tempfile::tempdir().unwrap();
    let out = sopen(tmp.path(), &["--version"], &[]);
    assert!(out.status.success());
    let all = text(&out.stdout);
    let line = all.lines().next().unwrap_or_default();
    let want = format!("sopen {} (", env!("CARGO_PKG_VERSION"));
    assert!(line.starts_with(&want), "{all}");
    assert!(line.ends_with(')'), "{all}");
}

/// The windows' fonts are JetBrains Mono (SIL OFL 1.1) and the VGA font (CC BY-SA 4.0): their
/// credits travel with the binary (a Homebrew install has nothing else), a line each, in
/// `--version` and the long help; `-V` stays the one version line.
#[test]
fn version_and_help_credit_the_fonts() {
    let tmp = tempfile::tempdir().unwrap();
    let credits = [
        "Font: JetBrains Mono NL by The JetBrains Mono Project Authors \
         (https://github.com/JetBrains/JetBrainsMono), SIL OFL 1.1",
        "Font: PxPlus IBM VGA 8x16 by VileR (The Ultimate Oldschool PC Font Pack, \
         https://int10h.org/oldschool-pc-fonts/), CC BY-SA 4.0",
    ];
    for args in [&["--version"][..], &["--help"][..]] {
        let out = sopen(tmp.path(), args, &[]);
        assert!(out.status.success(), "{args:?}");
        let said = text(&out.stdout);
        for credit in credits {
            assert!(said.lines().any(|l| l.trim() == credit), "{args:?}: {said}");
        }
    }
    let short = text(&sopen(tmp.path(), &["-V"], &[]).stdout);
    assert_eq!(short.lines().count(), 1, "{short}");
    assert!(
        !short.contains("VileR") && !short.contains("JetBrains"),
        "{short}"
    );
}

#[test]
fn missing_file_is_one_error_line() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("nope.txt");
    let out = sopen(tmp.path(), &[missing.to_str().unwrap()], &[]);
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.starts_with("sopen: "), "{err}");
    assert!(err.contains("no such file"), "{err}");
}

/// A binary file's dialog answered by `SOPEN_CHOICE` (no window): "save" copies it to
/// `SOPEN_SAVE_TO` and never over anything; "cancel" writes nothing.
#[test]
fn other_files_save_to_a_path_or_cancel_and_log_usage() {
    let tmp = tempfile::tempdir().unwrap();
    let blob = tmp.path().join("blob.bin");
    let body = [0u8, 1, 2, 3, 0xff];
    std::fs::write(&blob, body).unwrap();
    let out_dir = tmp.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let dest = out_dir.join("copy.bin");
    let save = [
        ("SOPEN_CHOICE", "save"),
        ("SOPEN_SAVE_TO", dest.to_str().unwrap()),
    ];
    let out = sopen(tmp.path(), &[blob.to_str().unwrap()], &save);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout).trim(),
        format!("saved {}", dest.display())
    );
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(
        files(&out_dir),
        std::slice::from_ref(&dest),
        "only the saved file (no staging left)"
    );
    let log = usage_lines(tmp.path());
    assert_eq!(log[0]["kind"], "other");
    assert_eq!(log[0]["ext"], "bin");
    assert_eq!(log[0]["action"], "open");
    assert_eq!(log[0]["host_hash"], "local");
    assert_eq!(log[0]["ok"], true);

    // Again: the path is taken now. Not replaced; the next free name is named.
    std::fs::write(&dest, b"mine").unwrap();
    let out = sopen(tmp.path(), &[blob.to_str().unwrap()], &save);
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert!(err.contains("exists; not replaced"), "{err}");
    assert!(err.contains("copy-1.bin"), "{err}");
    assert_eq!(std::fs::read(&dest).unwrap(), b"mine");
    assert!(!out_dir.join("copy-1.bin").exists());

    // A folder: the file's own name inside it.
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[
            ("SOPEN_CHOICE", "save"),
            ("SOPEN_SAVE_TO", out_dir.to_str().unwrap()),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(std::fs::read(out_dir.join("blob.bin")).unwrap(), body);

    // Cancel: nothing written.
    let before = files(&out_dir);
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[("SOPEN_CHOICE", "cancel")],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("sopen: cancelled"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(files(&out_dir), before);
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[("SOPEN_CHOICE", "maybe")],
    );
    assert_eq!(out.status.code(), Some(1));
}

/// A windowless "Save to…" (`SOPEN_CHOICE=save` into `out`) of a 3 MiB file, held at its first
/// megabyte by `SOPEN_SAVE_HOLD_MS`: the running sopen, and its private staging folder in `out`
/// once `part` holds bytes. The child is killed and reaped when this goes.
struct HeldSave {
    child: Option<std::process::Child>,
    staging: PathBuf,
    /// Its outputs, read while it runs ([`collected`]).
    stdout: std::sync::mpsc::Receiver<Vec<u8>>,
    stderr: std::sync::mpsc::Receiver<Vec<u8>>,
}

/// [`HeldSave::start`]'s hold, in milliseconds: longer than every wait of a test before and after
/// its signal together — the part's [`HANG_GUARD`], another save's whole run ([`RUN_LIMIT`]), the
/// signal's [`HANG_GUARD`] — so the hold never runs out within a test, and only a cancel ends the
/// save (F-timing).
const SAVE_HOLD_MS: &str = "300000";

impl HeldSave {
    fn start(home: &Path, out: &Path) -> Self {
        Self::start_held(home, out, SAVE_HOLD_MS)
    }

    /// [`HeldSave::start`] with `hold` for `SOPEN_SAVE_HOLD_MS` (`<ms>:stalled`: a hold that
    /// no cancel ends).
    fn start_held(home: &Path, out: &Path, hold: &str) -> Self {
        let big = home.join("big.bin");
        let bytes: Vec<u8> = (0..=255u8).cycle().take(3 << 20).collect();
        std::fs::write(&big, bytes).unwrap();
        let mut cmd = sopen_command(home);
        cmd.arg(&big)
            .env("SOPEN_CHOICE", "save")
            .env("SOPEN_SAVE_TO", out)
            .env("SOPEN_SAVE_HOLD_MS", hold)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        let (stdout, stderr) = (
            collected(child.stdout.take()),
            collected(child.stderr.take()),
        );
        let mut held = Self {
            child: Some(child),
            staging: PathBuf::new(),
            stdout,
            stderr,
        };
        let deadline = std::time::Instant::now() + HANG_GUARD;
        loop {
            let filling = staging_in(out)
                .into_iter()
                .find(|s| std::fs::metadata(s.join("part")).is_ok_and(|m| m.len() > 0));
            if let Some(staging) = filling {
                held.staging = staging;
                return held;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the save did not start filling its part in {HANG_GUARD:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Sends `signal` to the sopen alone (not its group) — never once it has been reaped, when
    /// its pid may be another process's.
    fn signal(&mut self, signal: i32) {
        let child = self.child.as_mut().unwrap();
        assert!(
            child.try_wait().unwrap().is_none(),
            "sopen had ended before signal {signal}"
        );
        // SAFETY: the child is ours and not reaped yet, so the id is still its own.
        assert_eq!(unsafe { libc::kill(child.id() as i32, signal) }, 0);
    }

    /// Whether the sopen is still running.
    fn running(&mut self) -> bool {
        self.child.as_mut().unwrap().try_wait().unwrap().is_none()
    }

    /// Whether the sopen catches `signal` now, as the system says of another process: Linux's
    /// `/proc/<pid>/status` (`SigCgt`). `None` elsewhere: macOS says it nowhere that follows a
    /// delivery (its `kinfo_proc`'s catch mask still has a one-delivery handler after it ran).
    fn catches(&self, signal: i32) -> Option<bool> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let pid = self.child.as_ref().unwrap().id();
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let mask = status.lines().find_map(|l| l.strip_prefix("SigCgt:"))?;
        let mask = u64::from_str_radix(mask.trim(), 16).ok()?;
        Some(mask & (1 << (signal - 1)) != 0)
    }

    /// Its status once it has exited — the guard then has nothing left to kill — and its
    /// outputs to their ends: each at most [`HANG_GUARD`], a ceiling for a hang only.
    fn ended(mut self, why: &str) -> Output {
        let deadline = std::time::Instant::now() + HANG_GUARD;
        let status = loop {
            if let Some(status) = self.child.as_mut().unwrap().try_wait().unwrap() {
                break status;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "sopen did not end within {HANG_GUARD:?} {why}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        self.child = None;
        let end = |rx: &std::sync::mpsc::Receiver<Vec<u8>>, pipe: &str| {
            rx.recv_timeout(HANG_GUARD).unwrap_or_else(|_| {
                panic!("sopen ended {status}, but its {pipe} did not end within {HANG_GUARD:?}")
            })
        };
        Output {
            status,
            stdout: end(&self.stdout, "stdout"),
            stderr: end(&self.stderr, "stderr"),
        }
    }

    /// Sends `signal` to the sopen alone (not its group) and waits for its end, at most
    /// [`HANG_GUARD`] — a ceiling for a hang, never what a test checks: the hold
    /// ([`SAVE_HOLD_MS`]) outlives it, so an end within it is the signal's doing, and the code and
    /// lines the caller checks say how it ended (F-timing). The child stays under this guard
    /// until its exit has been seen: a panic on the way (the guard, a failed wait) still kills
    /// and reaps it.
    fn signalled(mut self, signal: i32) -> Output {
        self.signal(signal);
        self.ended(&format!("of signal {signal}"))
    }

    /// Where [`HeldSave::catches`] cannot say when a signal was taken: `signal` again and again —
    /// every 50 ms until sopen has ended, at most [`HANG_GUARD`] — and its output. It proves only
    /// that the signal, sent again, ends sopen, not after how many: the one delivery is
    /// `gui::binary::tests::the_save_watch_takes_one_signal_then_the_default_has_it`'s.
    fn signalled_until_it_ends(mut self, signal: i32) -> Output {
        let deadline = std::time::Instant::now() + HANG_GUARD;
        while self.running() {
            assert!(
                std::time::Instant::now() < deadline,
                "sopen did not end within {HANG_GUARD:?} of signal {signal} sent again and again"
            );
            self.signal(signal);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        self.ended("")
    }
}

impl Drop for HeldSave {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The names in `dir`, sorted.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The private staging folders (`.sopen-<16 hex>`) in `dir`.
fn staging_in(dir: &Path) -> Vec<PathBuf> {
    names_in(dir)
        .into_iter()
        .filter(|n| n.starts_with(".sopen-"))
        .map(|n| dir.join(n))
        .collect()
}

/// Ctrl-C (SIGINT) or SIGTERM during a "Save to…" without a window cancels it: the part and
/// its private folder are removed, nothing is saved, the terminal says so, and sopen ends with
/// 130 or 143 — it does not die mid-way with gigabytes left hidden in the folder.
#[test]
fn a_signal_cancels_a_windowless_save_and_leaves_nothing() {
    for (signal, code) in [(libc::SIGINT, 130), (libc::SIGTERM, 143)] {
        let tmp = tempfile::tempdir().unwrap();
        let out_dir = tmp.path().join("out");
        std::fs::create_dir(&out_dir).unwrap();
        let out = HeldSave::start(tmp.path(), &out_dir).signalled(signal);
        let err = text(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "signal {signal}: {err}");
        assert!(
            err.lines()
                .any(|l| l == "sopen: cancelled; nothing was saved"),
            "signal {signal}: {err}"
        );
        assert_eq!(text(&out.stdout), "", "signal {signal}");
        assert_eq!(
            names_in(&out_dir),
            Vec::<String>::new(),
            "signal {signal}: nothing saved, no staging left"
        );
    }
}

/// A transfer whose remote has stalled never gets to look at a cancel, so the first SIGTERM
/// changes nothing that can be seen — and must not make sopen unkillable: the same signal again
/// has its default disposition and ends sopen at once. What that leaves is what a SIGKILL
/// leaves, and the next save into the folder removes it.
///
/// The second is sent once the first has been taken, never after a pause (F-timing): two sent
/// before the first is delivered would be one, a cancel the stalled hold never looks at. Taken is
/// what the system says of sopen ([`HeldSave::catches`]): SIGTERM no longer caught — its handler
/// is for one delivery — and sopen still running; then exactly one more, and its end. Where that
/// is not said (macOS), SIGTERM is sent until sopen ends, and the one delivery is
/// `gui::binary::tests::the_save_watch_takes_one_signal_then_the_default_has_it`'s.
#[test]
fn a_second_signal_ends_a_stalled_windowless_save_and_the_next_save_sweeps_it() {
    use std::os::unix::process::ExitStatusExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let stalled = format!("{SAVE_HOLD_MS}:stalled");
    let mut held = HeldSave::start_held(tmp.path(), &out_dir, &stalled);
    let staging = held.staging.clone();
    let out = match held.catches(libc::SIGTERM) {
        Some(caught) => {
            assert!(caught, "the save's watch catches SIGTERM");
            held.signal(libc::SIGTERM);
            let deadline = std::time::Instant::now() + HANG_GUARD;
            while held.catches(libc::SIGTERM) == Some(true) && held.running() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the first SIGTERM was not taken within {HANG_GUARD:?}: still caught"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(
                held.running(),
                "the first signal ended it: it only asks for a cancel"
            );
            assert!(staging.join("part").exists(), "the first changed nothing");
            held.signalled(libc::SIGTERM)
        }
        None => held.signalled_until_it_ends(libc::SIGTERM),
    };
    assert_eq!(
        (out.status.code(), out.status.signal()),
        (None, Some(libc::SIGTERM)),
        "the second signal ends it: {}",
        text(&out.stderr)
    );
    assert!(
        staging.join("part").exists(),
        "ended mid-way: nothing cleaned"
    );

    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1, 2, 3, 0xff]).unwrap();
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[
            ("SOPEN_CHOICE", "save"),
            ("SOPEN_SAVE_TO", out_dir.to_str().unwrap()),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(names_in(&out_dir), ["blob.bin"], "the staging left is gone");
}

/// A cancelled save whose staging cannot be removed (here its private folder was made
/// read-only meanwhile) still says so, with the cancel: the folder left is named, never
/// dropped in silence.
#[test]
fn a_cancelled_save_that_cannot_remove_its_staging_says_so() {
    use std::os::unix::fs::PermissionsExt as _;
    // SAFETY: no arguments, no failure.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipping: root removes from a read-only folder");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let held = HeldSave::start(tmp.path(), &out_dir);
    let staging = held.staging.clone();
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o500)).unwrap();
    let out = held.signalled(libc::SIGINT);
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o700)).unwrap();
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(130), "{err}");
    let lines: Vec<&str> = err.lines().filter(|l| l.starts_with("sopen: ")).collect();
    assert_eq!(lines.len(), 2, "{err}");
    assert!(
        lines[0].starts_with(&format!(
            "sopen: the staging folder {} could not be removed (",
            staging.display()
        )) && lines[0].ends_with("; it is safe to delete"),
        "{err}"
    );
    assert_eq!(lines[1], "sopen: cancelled; nothing was saved");
    assert!(!out_dir.join("big.bin").exists(), "nothing was saved");
    assert!(staging.join("part").exists(), "what could not be removed");
}

/// A save that was killed outright (SIGKILL: nothing can clean up) leaves its staging folder;
/// the next save into the same folder removes it — its owner is dead, and it holds only sopen's
/// own staging files.
#[test]
fn the_next_save_sweeps_the_staging_a_killed_save_left() {
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let held = HeldSave::start(tmp.path(), &out_dir);
    let staging = held.staging.clone();
    let out = held.signalled(libc::SIGKILL);
    assert_eq!(out.status.code(), None, "killed");
    assert!(staging.join("part").exists(), "a kill cleans nothing up");

    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1, 2, 3, 0xff]).unwrap();
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[
            ("SOPEN_CHOICE", "save"),
            ("SOPEN_SAVE_TO", out_dir.to_str().unwrap()),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(names_in(&out_dir), ["blob.bin"], "the dead staging is gone");
}

/// The staging of a save that is still running belongs to it: another save into the same
/// folder leaves it alone (its lock is held), and the running one still ends cleanly.
#[test]
fn a_running_saves_staging_is_left_alone_by_another_save_there() {
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    std::fs::create_dir(&out_dir).unwrap();
    let held = HeldSave::start(tmp.path(), &out_dir);
    let staging = held.staging.clone();

    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1, 2, 3, 0xff]).unwrap();
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[
            ("SOPEN_CHOICE", "save"),
            ("SOPEN_SAVE_TO", out_dir.to_str().unwrap()),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let part = std::fs::metadata(staging.join("part"));
    assert!(
        part.is_ok_and(|m| m.len() > 0),
        "the running save's part was taken from under it: {:?}",
        names_in(&out_dir)
    );

    let out = held.signalled(libc::SIGINT);
    assert_eq!(out.status.code(), Some(130), "{}", text(&out.stderr));
    assert_eq!(names_in(&out_dir), ["blob.bin"]);
}

/// No display (Linux over ssh): the binary file is not asked about; its local path is printed
/// as before, with one line saying why.
#[cfg(target_os = "linux")]
#[test]
fn other_files_without_a_display_print_their_path() {
    let tmp = tempfile::tempdir().unwrap();
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1, 2, 3]).unwrap();
    let mut cmd = sopen_command(tmp.path());
    cmd.arg(&blob)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    let out = finished(cmd, "sopen without a display");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let real = std::fs::canonicalize(&blob).unwrap();
    assert_eq!(text(&out.stdout).trim(), real.to_str().unwrap());
    assert!(
        text(&out.stderr).contains("no display for a window"),
        "{}",
        text(&out.stderr)
    );
}

/// `--hex` opens any file — here a text file — in the hex editor; with `SOPEN_STATE` patches
/// and `SOPEN_AUTOSAVE` it saves them without a window, after a backup.
#[test]
fn hex_flag_saves_patches_to_a_text_file() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("notes.txt");
    std::fs::write(&file, "hello, world\n").unwrap();
    let out = sopen(
        tmp.path(),
        &["--hex", file.to_str().unwrap()],
        &[
            ("SOPEN_STATE", "at=0x7;patch=0:48,0x7:574F"),
            ("SOPEN_AUTOSAVE", "1"),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(std::fs::read(&file).unwrap(), b"Hello, WOrld\n");
    // The backup line on stderr (as under `sopen --tui`, whose screen stdout is), the result on
    // stdout.
    let said = text(&out.stderr);
    assert!(said.contains("backup of "), "{said}");
    let printed = text(&out.stdout);
    assert!(!printed.contains("backup of "), "{printed}");
    assert!(printed.contains("(3 bytes changed)"), "{printed}");
    let backups = files(&sopen::cache::backup_root(&tmp.path().join("cache")));
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(std::fs::read(&backups[0]).unwrap(), b"hello, world\n");
    let log = usage_lines(tmp.path());
    assert_eq!(
        (log[0]["kind"].as_str(), log[0]["action"].as_str()),
        (Some("text"), Some("save"))
    );
    // A patch past the end is an error; nothing is written.
    let out = sopen(
        tmp.path(),
        &["--hex", file.to_str().unwrap()],
        &[("SOPEN_STATE", "patch=0xd:00"), ("SOPEN_AUTOSAVE", "1")],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(std::fs::read(&file).unwrap(), b"Hello, WOrld\n");
    // Folders are not files.
    let out = sopen(tmp.path(), &["--hex", tmp.path().to_str().unwrap()], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("--hex opens files"),
        "{}",
        text(&out.stderr)
    );
    assert!(
        sopen(tmp.path(), &["--hex", "--app", "X", "a"], &[])
            .status
            .code()
            == Some(2)
    );
}

/// 06 §12 V17: a local file is untouched by streaming. It is read in place, so no stream is
/// made — `SOPEN_STREAM_STATS` prints no line — and the usage line says so: `bytes_fetched` 0
/// beside the file's size (06 §11).
#[test]
fn a_local_file_makes_no_stream() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("blob.bin");
    std::fs::write(&file, [0u8, 1, 2, 3, 0xff, 0xfe, 0, 0]).unwrap();
    let out = sopen(
        tmp.path(),
        &["--hex", file.to_str().unwrap()],
        &[
            ("SOPEN_STREAM_STATS", "1"),
            ("SOPEN_STATE", "patch=1:AA"),
            ("SOPEN_AUTOSAVE", "1"),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(std::fs::read(&file).unwrap()[..2], [0, 0xAA]);
    let said = text(&out.stderr);
    assert!(
        !said.lines().any(|line| line.starts_with("stream ")),
        "a local file got a stream: {said}"
    );
    let log = usage_lines(tmp.path());
    assert_eq!(log[0]["bytes_fetched"], 0, "{}", log[0]);
    assert_eq!(log[0]["bytes"], 8);
    assert_eq!(log[0]["fetch_ms"], 0);
}

/// A scripted save on a binary file must say what to open: the dialog would wait for an answer
/// no one gives (a scripted run ignores input). An error, not a window.
#[test]
fn autosave_on_a_binary_file_needs_the_hex_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1, 2, 3]).unwrap();
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[("SOPEN_STATE", "patch=0:ff"), ("SOPEN_AUTOSAVE", "1")],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let err = text(&out.stderr);
    assert!(err.contains("need SOPEN_CHOICE=hex"), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert_eq!(std::fs::read(&blob).unwrap(), [0, 1, 2, 3]);
}

/// The dialog answered "hex" for a binary file: the same hex save path.
#[test]
fn hex_choice_on_a_binary_file_saves_patches() {
    let tmp = tempfile::tempdir().unwrap();
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1, 2, 3]).unwrap();
    let out = sopen(
        tmp.path(),
        &[blob.to_str().unwrap()],
        &[
            ("SOPEN_CHOICE", "hex"),
            ("SOPEN_STATE", "patch=3:ff"),
            ("SOPEN_AUTOSAVE", "1"),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(std::fs::read(&blob).unwrap(), [0, 1, 2, 0xff]);
}

/// Exit 3: the file changed while the autosave waited; nothing of ours is written.
#[test]
fn hex_autosave_refuses_a_file_changed_meanwhile() {
    let tmp = tempfile::tempdir().unwrap();
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1, 2, 3]).unwrap();
    let mut child = sopen_command(tmp.path())
        .args(["--hex", blob.to_str().unwrap()])
        .env("SOPEN_STATE", "patch=0:ff")
        .env("SOPEN_AUTOSAVE", "1")
        .env("SOPEN_AUTOSAVE_DELAY_MS", "1000")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::BufRead;
    let mut lines = std::io::BufReader::new(child.stderr.take().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    assert!(first.starts_with("waiting "), "{first}");
    std::fs::write(&blob, b"another writer").unwrap();
    let err: String = lines.map(|l| l.unwrap() + "\n").collect();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(3), "{err}");
    assert!(err.contains("changed since it was opened"), "{err}");
    assert_eq!(std::fs::read(&blob).unwrap(), b"another writer");
    // The edits are listed where the refusal says: one `offset: bytes` line.
    let lists: Vec<_> = files(&sopen::cache::edits_root(&tmp.path().join("cache")))
        .into_iter()
        .filter(|p| p.to_string_lossy().contains("blob.bin.hexpatch-"))
        .collect();
    assert_eq!(lists.len(), 1, "{lists:?}");
    assert!(err.contains(lists[0].to_str().unwrap()), "{err}");
    let text = std::fs::read_to_string(&lists[0]).unwrap();
    assert!(text.lines().any(|l| l == "0x0: FF"), "{text}");
}

/// A folder opens in sopen's own file browser (owner message 12), not in an editor: VS Code
/// (`SOPEN_CODE`) is not run. `SOPEN_LIST` answers without a window, with what the browser
/// lists: the path, folders first, the footer. Text files still go to VS Code.
#[test]
fn a_folder_opens_in_the_browser_not_the_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let code = tmp.path().join("code");
    let record = tmp.path().join("code-record");
    write_stub(&code, recording_stub(&record));
    let dir = tmp.path().join("project");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("a.txt"), "text").unwrap();
    let out = sopen(
        tmp.path(),
        &[dir.to_str().unwrap()],
        &[("SOPEN_CODE", code.to_str().unwrap()), ("SOPEN_LIST", "1")],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let real = std::fs::canonicalize(&dir).unwrap();
    let listed = text(&out.stdout);
    let lines: Vec<&str> = listed.lines().collect();
    assert_eq!(lines[0], real.to_str().unwrap(), "{listed}");
    assert!(
        lines[1].starts_with("..") && lines[1].ends_with("<UP>"),
        "{listed}"
    );
    assert!(
        lines[2].starts_with("sub ") && lines[2].contains("<DIR>"),
        "{listed}"
    );
    assert!(
        lines[3].starts_with("a ") && lines[3].contains(" txt "),
        "{listed}"
    );
    assert!(lines[4].starts_with("2 Listed = 4 bytes"), "{listed}");
    assert!(!record.exists(), "VS Code was run for a folder");
    let log = usage_lines(tmp.path());
    assert_eq!(
        (log[0]["kind"].as_str(), log[0]["action"].as_str()),
        (Some("dir"), Some("open"))
    );
    // A scripted save has nothing to act on in a folder: an error, not a window no one can use.
    let out = sopen(
        tmp.path(),
        &[dir.to_str().unwrap()],
        &[("SOPEN_AUTOSAVE", "1")],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("is a folder"),
        "{}",
        text(&out.stderr)
    );
    // A text file still opens in VS Code.
    let out = sopen(
        tmp.path(),
        &[dir.join("a.txt").to_str().unwrap()],
        &[("SOPEN_CODE", code.to_str().unwrap())],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    // The CLI is detached (and a new script's first run can be slow): what it wrote, once it has.
    let seen = recorded(&record);
    assert_eq!(seen.trim(), real.join("a.txt").to_str().unwrap());
}

/// The line a [`recording_stub`] writes after its arguments: the record is whole.
const RECORDED: &str = "sopen-test-recorded";

/// A stand-in editor CLI that appends its arguments to `record`, a line each, then [`RECORDED`].
fn recording_stub(record: &Path) -> String {
    format!(
        "#!/bin/sh\n{{ printf '%s\\n' \"$@\"; echo {RECORDED}; }} >> '{}'\n",
        record.display()
    )
}

/// What a [`recording_stub`] wrote to `record`, once it has written it all — its arguments, a
/// line each, up to its [`RECORDED`] line, which is left out. sopen may count the CLI as handed
/// off before it has written — its wait for the CLI's exit is bounded (`SOPEN_EDITOR_WAIT`, 3 s)
/// — and `>>` makes the file before anything is written into it, so neither the file nor a
/// first line says the record is whole (F-timing: `left: []`). [`HANG_GUARD`] is a ceiling for a
/// CLI that never writes.
fn recorded(record: &Path) -> String {
    let deadline = std::time::Instant::now() + HANG_GUARD;
    let end = format!("{RECORDED}\n");
    loop {
        let seen = std::fs::read_to_string(record).unwrap_or_default();
        if let Some(args) = seen.strip_suffix(&end) {
            return args.to_string();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} is not whole within {HANG_GUARD:?}: {seen:?}",
            record.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Runs sopen and waits at most 20 s for it: a run that is still there then (it opened a
/// window and waits for its owner) is killed and reaped, and `None` is returned.
fn sopen_within_20s(home: &Path, args: &[&str], env: &[(&str, &str)]) -> Option<Output> {
    let mut cmd = sopen_command(home);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        if child.try_wait().unwrap().is_some() {
            return Some(child.wait_with_output().unwrap());
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The browser's receipt hooks are read before its window opens: a `SOPEN_KEYS` step that names
/// no key, and a `SOPEN_STATE` mode that is neither, end the run with the reason and no window.
/// A run that does not end (it went on to open the window) is killed after 20 s and fails here.
#[test]
fn the_browsers_hooks_are_checked_before_its_window() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("project");
    std::fs::create_dir(&dir).unwrap();
    // A display's name is enough to take the browser's route: the hooks are read before any
    // window is made.
    let display = ("DISPLAY", ":77");
    for (hook, value, want) in [
        (
            "SOPEN_KEYS",
            "F5,F99",
            "SOPEN_KEYS: 'F99': unknown key 'F99'",
        ),
        ("SOPEN_KEYS", "Hyper+F5", "unknown modifier 'Hyper'"),
        (
            "SOPEN_STATE",
            "mode=both",
            "mode must be 'dual' or 'preview'",
        ),
    ] {
        let out = sopen_within_20s(
            tmp.path(),
            &[dir.to_str().unwrap()],
            &[display, (hook, value)],
        )
        .unwrap_or_else(|| panic!("{hook}={value}: sopen went on to its window (killed)"));
        let err = text(&out.stderr);
        assert!(
            !out.status.success() && err.contains(want),
            "{hook}={value}: {err}"
        );
    }
}

/// No display (Linux over ssh): a folder cannot show the browser; it opens in the editor as
/// before message 12, and one line says why.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_without_a_display_opens_in_the_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let code = tmp.path().join("code");
    let record = tmp.path().join("code-record");
    write_stub(&code, recording_stub(&record));
    let dir = tmp.path().join("project");
    std::fs::create_dir(&dir).unwrap();
    let mut cmd = sopen_command(tmp.path());
    cmd.arg(&dir)
        .env("SOPEN_CODE", &code)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    let out = finished(cmd, "sopen without a display");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("no display"),
        "{}",
        text(&out.stderr)
    );
    let seen = recorded(&record);
    assert_eq!(
        seen.trim(),
        std::fs::canonicalize(&dir).unwrap().to_str().unwrap()
    );
}

#[test]
fn code_takes_priority_over_zed_for_text() {
    let tmp = tempfile::tempdir().unwrap();
    let code = tmp.path().join("code");
    let zed = tmp.path().join("zed");
    let code_record = tmp.path().join("code-record");
    let zed_record = tmp.path().join("zed-record");
    for (exe, record) in [(&code, &code_record), (&zed, &zed_record)] {
        write_stub(exe, recording_stub(record));
    }
    let dir = tmp.path().join("project # % 한글");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("hello world.txt");
    std::fs::write(&file, "text").unwrap();
    // `sopen_command`'s VSCODE_EXTENSIONS has no Remote - SSH: a local path uses VS Code anyway.
    let out = sopen(
        tmp.path(),
        &[file.to_str().unwrap()],
        &[
            ("SOPEN_CODE", code.to_str().unwrap()),
            ("SOPEN_ZED", zed.to_str().unwrap()),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("in VS Code"),
        "{}",
        text(&out.stdout)
    );
    let seen = recorded(&code_record);
    assert_eq!(
        seen.lines().collect::<Vec<_>>(),
        [std::fs::canonicalize(&file)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string()]
    );
    assert!(!zed_record.exists());
}

/// VS Code's CLI failing is the error, and Zed is not tried instead. `SOPEN_EDITOR_WAIT=60`:
/// the failure is seen even when a loaded machine takes seconds to start the CLI and see it fail
/// (the usual 3 s once ran out first and the run "succeeded"); the wait ends at its exit.
#[test]
fn code_failure_does_not_open_zed() {
    let tmp = tempfile::tempdir().unwrap();
    let code = tmp.path().join("code");
    let zed = tmp.path().join("zed");
    let marker = tmp.path().join("zed-opened");
    write_stub(&code, "#!/bin/sh\nexit 42\n");
    write_stub(&zed, format!("#!/bin/sh\ntouch '{}'\n", marker.display()));
    let file = tmp.path().join("notes.txt");
    std::fs::write(&file, "text").unwrap();
    let out = sopen(
        tmp.path(),
        &[file.to_str().unwrap()],
        &[
            ("SOPEN_CODE", code.to_str().unwrap()),
            ("SOPEN_ZED", zed.to_str().unwrap()),
            ("SOPEN_EDITOR_WAIT", "60"),
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("42"), "{}", text(&out.stderr));
    assert!(!marker.exists());
}

/// `SOPEN_EDITOR_WAIT` is a number of seconds, at most 120: no value makes sopen wait for an
/// editor CLI that never exits (`exit`, once "until it exits", is not a number: the usual 3 s).
/// The stand-in runs until the test ends it, so sopen's end — within [`sopen`]'s run limit — is
/// its own wait's end, whatever the machine's speed; which wait a value gives (3 s for `exit`)
/// is `zed`'s `the_editor_wait_is_seconds_and_bounded`, no clock here (F-timing).
#[test]
fn an_editor_cli_that_never_exits_is_waited_for_a_bounded_time() {
    let tmp = tempfile::tempdir().unwrap();
    // The stand-in runs for as long as this file exists: removed at the end (and with the temp
    // folder), so it never outlives the test, and no pid is ever signalled.
    let alive = tmp.path().join("alive");
    std::fs::write(&alive, b"").unwrap();
    let code = tmp.path().join("code");
    write_stub(
        &code,
        format!(
            "#!/bin/sh\nwhile [ -e '{}' ]; do sleep 0.1; done\n",
            alive.display()
        ),
    );
    let file = tmp.path().join("notes.txt");
    std::fs::write(&file, "text").unwrap();
    let out = sopen(
        tmp.path(),
        &[file.to_str().unwrap()],
        &[
            ("SOPEN_CODE", code.to_str().unwrap()),
            ("SOPEN_EDITOR_WAIT", "exit"),
        ],
    );
    std::fs::remove_file(&alive).unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
}

#[test]
fn text_goes_to_the_editor_command() {
    let tmp = tempfile::tempdir().unwrap();
    // A stand-in Zed CLI that records its argument.
    let record = tmp.path().join("zed-args");
    let fake = tmp.path().join("fake-zed");
    write_stub(&fake, recording_stub(&record));
    let dir = tmp.path().join("proj");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("Makefile"), "all:\n\ttrue\n").unwrap();

    let zed = [("SOPEN_ZED", fake.to_str().unwrap())];
    let out = sopen(tmp.path(), &[dir.join("Makefile").to_str().unwrap()], &zed);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).starts_with("opened "),
        "{}",
        text(&out.stdout)
    );
    // The CLI is detached: what it wrote, once it has written it all.
    let seen = recorded(&record);
    let real = std::fs::canonicalize(&dir).unwrap();
    assert_eq!(
        seen.lines().collect::<Vec<_>>(),
        [real.join("Makefile").to_str().unwrap().to_string()]
    );
    // No Zed: local text runs $VISUAL in place.
    let out = sopen(
        tmp.path(),
        &[dir.join("Makefile").to_str().unwrap()],
        &[("SOPEN_ZED", ""), ("VISUAL", "true")],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// A stand-in `busctl` in `<home>/raise-bin` that records each call's arguments as one line in
/// `<home>/busctl-calls`, copies the script it is asked to load to `<home>/busctl-script`, and
/// answers by the exact method name as KWin does; with `FAKE_FAIL` set, loadScript fails.
/// Returns that bin dir, the calls file and the script copy.
fn fake_busctl(home: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let bin = home.join("raise-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let calls = home.join("busctl-calls");
    let script = home.join("busctl-script");
    let busctl = bin.join("busctl");
    write_stub(
        &busctl,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{calls}'\n\
             case $6 in\n\
             unloadScript) printf 'b true\\n';;\n\
             loadScript) cat \"$8\" > '{script}'\n\
             if [ -n \"$FAKE_FAIL\" ]; then echo 'Call failed: Access denied' >&2; exit 1; fi\n\
             printf 'i 7\\n';;\n\
             esac\n",
            calls = calls.display(),
            script = script.display(),
        ),
    );
    // Run once first: the first start of a new executable can be slow (macOS checks it), and
    // each call has a deadline.
    Command::new(&busctl).arg("warm").output().unwrap();
    std::fs::remove_file(&calls).unwrap();
    (bin, calls, script)
}

fn lines_of(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// One script loaded, run and unloaded once under one name, and the script file gone.
fn assert_one_run(calls: &[String]) {
    assert_eq!(calls.len(), 3, "{calls:?}");
    let words: Vec<&str> = calls[0].split(' ').collect();
    let (file, name) = (words[7], words[8]);
    assert_eq!(
        calls,
        [
            format!(
                "--user call org.kde.KWin /Scripting org.kde.kwin.Scripting loadScript ss {file} {name}"
            ),
            "--user call org.kde.KWin /Scripting/Script7 org.kde.kwin.Script run".to_string(),
            format!(
                "--user call org.kde.KWin /Scripting org.kde.kwin.Scripting unloadScript s {name}"
            ),
        ]
    );
    assert!(!Path::new(file).exists(), "{file} left behind");
}

/// The detached child (`sopen --raise-window`): one script for the opened name, loaded, run,
/// held about 3 s and unloaded, silently; a failing load is unloaded at once, silently too.
#[test]
fn the_raise_child_asks_kwin_and_cleans_up() {
    let tmp = tempfile::tempdir().unwrap();
    let (bin, calls, script) = fake_busctl(tmp.path());
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let started = std::time::Instant::now();
    let out = sopen(
        tmp.path(),
        &["--raise-window", "code", "--raise-caption=-it's \"한글\"\n"],
        &[("PATH", &path)],
    );
    let took = started.elapsed();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        (text(&out.stdout), text(&out.stderr)),
        (String::new(), String::new())
    );
    assert_one_run(&lines_of(&calls));
    assert!(
        took >= std::time::Duration::from_secs(3),
        "not held: {took:?}"
    );
    // The name, as one escaped string literal.
    let loaded = std::fs::read_to_string(&script).unwrap();
    assert!(
        loaded.contains("const opened = \"-it\\u0027s \\u0022\\ud55c\\uae00\\u0022\\u000a\";"),
        "{loaded}"
    );

    std::fs::remove_file(&calls).unwrap();
    let started = std::time::Instant::now();
    let out = sopen(
        tmp.path(),
        &["--raise-window", "zed", "--raise-caption=proj"],
        &[("PATH", &path), ("FAKE_FAIL", "1")],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        (text(&out.stdout), text(&out.stderr)),
        (String::new(), String::new())
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    let seen = lines_of(&calls);
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(seen[0].contains(" loadScript ss "), "{seen:?}");
    assert!(seen[1].contains(" unloadScript s "), "{seen:?}");
}

/// After VS Code took a text file (a folder opens in sopen's own browser, owner message 12; the
/// browser's F4 raises the same way): on KDE Plasma (Linux) sopen brings its window to the user; not
/// elsewhere, not with SOPEN_RAISE=0, and a failing client changes nothing sopen says or exits
/// with. By default the script runs detached and sopen returns at once.
#[test]
fn the_editor_window_is_brought_to_the_user_on_kde_only() {
    let tmp = tempfile::tempdir().unwrap();
    let (bin, calls, script) = fake_busctl(tmp.path());
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let code = tmp.path().join("code");
    write_stub(&code, "#!/bin/sh\nexit 0\n");
    let dir = tmp.path().join("project");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("notes.txt");
    std::fs::write(&file, "text").unwrap();
    let kde = cfg!(target_os = "linux");
    let open = |desktop: &str, raise: Option<&str>, fail: bool| {
        let _ = std::fs::remove_file(&calls);
        let _ = std::fs::remove_file(&script);
        let mut cmd = sopen_command(tmp.path());
        cmd.arg(&file)
            .env("SOPEN_CODE", &code)
            .env("PATH", &path)
            .env("XDG_CURRENT_DESKTOP", desktop);
        match raise {
            Some(mode) => cmd.env("SOPEN_RAISE", mode),
            None => cmd.env_remove("SOPEN_RAISE"),
        };
        if fail {
            cmd.env("FAKE_FAIL", "1");
        }
        let started = std::time::Instant::now();
        let out = cmd.output().unwrap();
        (out, started.elapsed())
    };

    let (out, _) = open("KDE", Some("wait"), false);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let opened = text(&out.stdout);
    assert!(
        opened.starts_with("opened ") && opened.ends_with(" in VS Code\n"),
        "{opened}"
    );
    assert_eq!(text(&out.stderr), "");
    if kde {
        assert_one_run(&lines_of(&calls));
        let loaded = std::fs::read_to_string(&script).unwrap();
        assert!(loaded.contains("const opened = \"notes.txt\";"), "{loaded}");
    } else {
        assert_eq!(lines_of(&calls), Vec::<String>::new(), "not Linux: no call");
    }

    for (desktop, raise) in [
        ("GNOME", Some("wait")),
        ("ubuntu:GNOME", None),
        ("KDE", Some("0")),
    ] {
        let (out, _) = open(desktop, raise, false);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), opened, "{desktop} {raise:?}");
        assert_eq!(
            lines_of(&calls),
            Vec::<String>::new(),
            "{desktop} {raise:?}"
        );
    }

    // KWin refusing: the same line, no error, exit 0.
    let (out, _) = open("KDE", Some("wait"), true);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), opened);
    assert_eq!(text(&out.stderr), "");
    if kde {
        assert_eq!(lines_of(&calls).len(), 2, "{:?}", lines_of(&calls));
    }

    // Detached (the default): sopen returns at once; the script is unloaded after it.
    let (out, took) = open("KDE", None, false);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), opened);
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    if kde {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while lines_of(&calls).len() < 3 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // The script file's removal may lag the last line by a moment.
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_one_run(&lines_of(&calls));
    } else {
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(lines_of(&calls), Vec::<String>::new(), "not Linux: no call");
    }
}

#[test]
fn app_selection_does_not_open_code() {
    let tmp = tempfile::tempdir().unwrap();
    let code = tmp.path().join("code");
    let marker = tmp.path().join("code-opened");
    write_stub(&code, format!("#!/bin/sh\ntouch '{}'\n", marker.display()));
    let file = tmp.path().join("notes.txt");
    std::fs::write(&file, "text").unwrap();
    let out = sopen(
        tmp.path(),
        &[file.to_str().unwrap(), "--app", "NoSuchAppSopenTest"],
        &[("SOPEN_CODE", code.to_str().unwrap())],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(!marker.exists());
}

#[test]
fn cut_on_a_local_file_writes_a_sibling() {
    let tmp = tempfile::tempdir().unwrap();
    let ffmpeg = std::env::var("SOPEN_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let wav = tmp.path().join("a.wav");
    let generated = Command::new(&ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=4"])
        .arg(&wav)
        .status();
    match generated {
        Ok(s) if s.success() => {}
        _ if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
            panic!("SOPEN_REQUIRE_FFMPEG is set but ffmpeg did not run")
        }
        _ => {
            eprintln!("skipping cut CLI test: ffmpeg not available");
            return;
        }
    }
    let out = sopen(
        tmp.path(),
        &["cut", wav.to_str().unwrap(), "1", "0:03"],
        &[],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let printed = text(&out.stdout);
    assert!(printed.trim().ends_with("/a.cut-1-3.wav"), "{printed}");
    assert!(Path::new(printed.trim()).is_file());
    let bad = sopen(tmp.path(), &["cut", wav.to_str().unwrap(), "3", "1"], &[]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(
        text(&bad.stderr).contains("must be after"),
        "{}",
        text(&bad.stderr)
    );
}

#[test]
fn app_that_does_not_exist_is_one_error_line() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("data.bin");
    std::fs::write(&file, [1u8, 2, 3]).unwrap();
    let out = sopen(
        tmp.path(),
        &[file.to_str().unwrap(), "--app", "NoSuchAppSopenTest"],
        &[],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let err = text(&out.stderr);
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("NoSuchAppSopenTest"), "{err}");
}

fn small_png(path: &Path) {
    let img = image::RgbImage::from_fn(48, 32, |x, y| {
        image::Rgb([(x * 5) as u8, (y * 7) as u8, 90])
    });
    img.save(path).unwrap();
}

/// Files under `dir`, recursively; an absent `dir` has none, any other error fails the test.
fn files(dir: &Path) -> Vec<std::path::PathBuf> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => panic!("cannot list {}: {e}", dir.display()),
    };
    let mut out = Vec::new();
    for entry in entries {
        let p = entry
            .unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()))
            .path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn image_autosave_backs_up_then_overwrites() {
    let tmp = tempfile::tempdir().unwrap();
    let png = tmp.path().join("shot.png");
    small_png(&png);
    let before = std::fs::read(&png).unwrap();
    let out = sopen(
        tmp.path(),
        &[png.to_str().unwrap()],
        &[
            ("SOPEN_STATE", "rect=4,4,24,16;op=pixelize;block=8"),
            ("SOPEN_AUTOSAVE", "1"),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    assert!(said.contains("backup of "), "{said}");
    let printed = text(&out.stdout);
    assert!(printed.contains("saved "), "{printed}");
    let after = std::fs::read(&png).unwrap();
    assert_ne!(after, before);
    let saved = image::load_from_memory(&after).unwrap();
    assert_eq!((saved.width(), saved.height()), (48, 32));
    let backups = files(&sopen::cache::backup_root(&tmp.path().join("cache")));
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(std::fs::read(&backups[0]).unwrap(), before);
    let log = std::fs::read_to_string(tmp.path().join("state/usage.jsonl")).unwrap();
    let v: serde_json::Value = serde_json::from_str(log.trim()).unwrap();
    assert_eq!(
        (v["kind"].as_str(), v["action"].as_str()),
        (Some("image"), Some("save"))
    );
}

#[test]
fn image_autosave_refuses_a_file_changed_meanwhile() {
    let tmp = tempfile::tempdir().unwrap();
    let png = tmp.path().join("shot.png");
    small_png(&png);
    let mut child = sopen_command(tmp.path())
        .arg(&png)
        .env("SOPEN_STATE", "rect=0,0,8,8;op=crop")
        .env("SOPEN_AUTOSAVE", "1")
        .env("SOPEN_AUTOSAVE_DELAY_MS", "1000")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Change the file once sopen has opened it and is waiting to save.
    use std::io::BufRead;
    let mut lines = std::io::BufReader::new(child.stderr.take().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    assert!(first.starts_with("waiting "), "{first}");
    std::fs::write(&png, b"another writer").unwrap();
    let err: String = lines.map(|l| l.unwrap() + "\n").collect();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(3), "{err}");
    assert!(err.contains("changed since it was opened"), "{err}");
    assert_eq!(std::fs::read(&png).unwrap(), b"another writer");
    let kept: Vec<_> = files(&sopen::cache::edits_root(&tmp.path().join("cache")))
        .into_iter()
        .filter(|p| p.to_string_lossy().contains(".conflict-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(err.contains(kept[0].to_str().unwrap()), "{err}");
}

#[test]
fn media_autoexport_writes_a_sibling() {
    let tmp = tempfile::tempdir().unwrap();
    let ffmpeg = std::env::var("SOPEN_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let wav = tmp.path().join("talk.wav");
    let generated = Command::new(&ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=4"])
        .arg(&wav)
        .status();
    match generated {
        Ok(s) if s.success() => {}
        _ if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
            panic!("SOPEN_REQUIRE_FFMPEG is set but ffmpeg did not run")
        }
        _ => {
            eprintln!("skipping autoexport test: ffmpeg not available");
            return;
        }
    }
    let out = sopen(
        tmp.path(),
        &[wav.to_str().unwrap()],
        &[("SOPEN_STATE", "in=1;out=2.5"), ("SOPEN_AUTOEXPORT", "1")],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let printed = text(&out.stdout);
    assert!(printed.contains("/talk.cut-1-2.5.wav"), "{printed}");
    assert!(tmp.path().join("talk.cut-1-2.5.wav").is_file());
    // An image op on media is a hook error, not a silent no-op.
    let bad = sopen(
        tmp.path(),
        &[wav.to_str().unwrap()],
        &[("SOPEN_STATE", "op=crop"), ("SOPEN_AUTOEXPORT", "1")],
    );
    assert_eq!(bad.status.code(), Some(1));
}

// ---------------------------------------------------------------------------------------------
// Where it opens (spec §4a). `ssh` is a stand-in: it answers `ssh -G`, records the call that runs
// sopen on the target (`argv`; every call, in `calls`, and `<its pid> <its parent's>`, in
// `ssh-pids`), and then
// runs it as OpenSSH does — the words after the destination
// joined with spaces, `sh -c "<line>"` on the "target" (here, in a home of its own, with a
// PATH of only the tools the script uses and a display set; the script's Linux branch has its
// own tests). The target has nothing installed: no sopen on that PATH, and the absolute install
// paths in the command are pointed at a directory that does not exist, so a sopen installed on
// the test machine is never run. `FAKE_SSH_EXIT` stops it before the run, with that code;
// `FAKE_SSH_TAKEN=<port>` fails a `-R` on that port (bound to 127.0.0.1) as ssh does with
// `ExitOnForwardFailure`; `FAKE_SSH_LINGER=1` keeps it running after the target's command ends,
// its output closed, as a real ssh waits for the forwarded connections a browser keeps open (and
// hands its output to the session, which has ended). As sshd does, it opens the forward's
// listener before the target's command starts: a loopback LISTEN row for the `-R` port goes into
// the `SOPEN_LISTENERS` table, if one is set (`FAKE_SSH_NO_BIND=1`: no row, a listener HOST
// cannot see). The target's stand-in sopen prints `FAKE_SOPEN_SAY` (its lines), if set — with
// `FAKE_SOPEN_PACE=<seconds>`, one at a time, that long after each — and with
// `FAKE_SOPEN_HOLD=1` then reads its input to the end, as HOST's half of a tunnel holds, before
// it exits — so it plays a HOST sopen of any version, cues included (09 §7). With
// `FAKE_SOPEN_UNKNOWN=<flag>` it is a sopen that does not know that flag: given it, it prints
// clap's usage error for it on its stderr and exits 2 before anything else, as clap does.

/// A target name no test machine has.
const HOST: &str = "sopen-test-target";

/// What the fake `ssh -G` reports; nothing binds it. Short, so no temp dir is too long for it.
const CONTROL_PATH: &str = "/s/cm-test";

/// Where the target looks for sopen besides PATH (spec §4a), outside the target's home; the fake
/// ssh points them elsewhere.
const INSTALLED: [&str; 3] = [
    "/opt/homebrew/bin/sopen",
    "/usr/local/bin/sopen",
    "/home/linuxbrew/.linuxbrew/bin/sopen",
];

/// The tools the target's script runs besides shell builtins (its Linux display branch is not
/// taken: the fake target has a display).
const TARGET_TOOLS: [&str; 3] = ["env", "sh", "uname"];

/// `name` on the test process's PATH: the first absolute, executable file, canonicalized.
fn which(name: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .filter_map(|dir| dir.join(name).canonicalize().ok())
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// A stand-in ssh in `<home>/fake-ssh`. With `FAKE_SSH_LINGER` it stays after HOST's command, as
/// OpenSSH does for a browser's forwarded connections: while its `linger` file exists — made
/// here, removed when this goes — so it never ends by itself within a test and nothing has to
/// signal it there (the tunnel's watcher still ends it with SIGTERM).
struct FakeSsh {
    dir: std::path::PathBuf,
    path: String,
    /// A sopen for the target that records its arguments (`FAKE_SOPEN_EXIT` = its exit code,
    /// `FAKE_SOPEN_SIGNAL` = a signal it sends itself).
    sopen: std::path::PathBuf,
}

impl FakeSsh {
    fn new(home: &Path) -> Self {
        let dir = home.join("fake-ssh");
        let target_path = dir.join("target-path");
        std::fs::create_dir_all(&target_path).unwrap();
        for tool in TARGET_TOOLS {
            let real = which(tool).unwrap_or_else(|| panic!("{tool} is not on PATH"));
            std::os::unix::fs::symlink(real, target_path.join(tool)).unwrap();
        }
        let unplug: String = INSTALLED
            .iter()
            .map(|p| format!(" -e 's|{p}|{}/not-installed{p}|g'", dir.display()))
            .collect();
        write_stub(
            dir.join("ssh"),
            format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = -G ]; then printf 'controlpath {CONTROL_PATH}\\nconnecttimeout none\\n'; exit 0; fi\n\
                 for a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{dir}/argv'\n\
                 printf '%s %s\\n' \"$$\" \"$PPID\" >> '{dir}/ssh-pids'\n\
                 {{ for a in \"$@\"; do printf '%s\\n' \"$a\"; done; echo ---; }} >> '{dir}/calls'\n\
                 if [ -n \"${{FAKE_SSH_EXIT:-}}\" ]; then exit \"$FAKE_SSH_EXIT\"; fi\n\
                 fwd=; prev=; for a in \"$@\"; do if [ \"$prev\" = -R ]; then fwd=$a; fi; prev=$a; done\n\
                 if [ -n \"${{FAKE_SSH_TAKEN:-}}\" ]; then case $fwd in \"127.0.0.1:$FAKE_SSH_TAKEN\":*) \
                 echo \"Error: remote port forwarding failed for listen port $FAKE_SSH_TAKEN\" >&2; exit 255;; esac; fi\n\
                 if [ -n \"${{SOPEN_LISTENERS:-}}\" ] && [ -z \"${{FAKE_SSH_NO_BIND:-}}\" ]; then case $fwd in \
                 127.0.0.1:*) p=${{fwd#127.0.0.1:}}; printf 'tcp4 0 0 127.0.0.1.%s *.* LISTEN 0\\n' \"${{p%%:*}}\" >> \"$SOPEN_LISTENERS\";; \
                 \\[::1\\]:*) p=${{fwd#*]:}}; printf 'tcp6 0 0 ::1.%s *.* LISTEN 0\\n' \"${{p%%:*}}\" >> \"$SOPEN_LISTENERS\";; esac; fi\n\
                 while [ \"$#\" -gt 0 ] && [ \"$1\" != -- ]; do shift; done\n\
                 shift\n\
                 line=$(printf '%s' \"$*\" | sed{unplug})\n\
                 mkdir -p '{dir}/target-home'\n\
                 if [ -n \"${{FAKE_SSH_LINGER:-}}\" ]; then \
                 HOME='{dir}/target-home' PATH='{dir}/target-path' DISPLAY=:99 /bin/sh -c \"$line\"; \
                 exec >/dev/null; trap '' INT HUP; while [ -e '{dir}/linger' ]; do sleep 1; done; exit 0; fi\n\
                 HOME='{dir}/target-home' PATH='{dir}/target-path' DISPLAY=:99 exec /bin/sh -c \"$line\"\n",
                dir = dir.display()
            ),
        );
        // A sopen on this machine's PATH (first on it, beside the fake ssh) that the target must
        // never run: it leaves `decoy-ran` behind.
        write_stub(
            dir.join("sopen"),
            format!("#!/bin/sh\n: > '{}/decoy-ran'\n", dir.display()),
        );
        let sopen = dir.join("target-sopen");
        // The target's PATH has no `sleep`: the pace runs this machine's, by its path.
        let sleep = which("sleep").expect("sleep is not on PATH");
        write_stub(
            &sopen,
            format!(
                "#!/bin/sh\n\
                 if [ -n \"${{FAKE_SOPEN_UNKNOWN:-}}\" ]; then for a in \"$@\"; do \
                 if [ \"$a\" = \"$FAKE_SOPEN_UNKNOWN\" ]; then printf \"error: unexpected argument \
                 '%s' found\\n\\n  tip: a similar argument exists: '--tui'\\n\\nUsage: sopen --here \
                 --tui [SOURCE]\\n\\nFor more information, try '--help'.\\n\" \"$a\" >&2; exit 2; fi; \
                 done; fi\n\
                 for a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{dir}/sopen-argv'\n\
                 if [ -n \"${{FAKE_SOPEN_SIGNAL:-}}\" ]; then kill -\"$FAKE_SOPEN_SIGNAL\" $$; fi\n\
                 if [ -n \"${{FAKE_SOPEN_PACE:-}}\" ]; then printf '%s\\n' \"$FAKE_SOPEN_SAY\" | \
                 while IFS= read -r l; do printf '%s\\n' \"$l\"; '{sleep}' \"$FAKE_SOPEN_PACE\"; done\n\
                 elif [ -n \"${{FAKE_SOPEN_SAY:-}}\" ]; then printf '%s\\n' \"$FAKE_SOPEN_SAY\"; fi\n\
                 if [ -n \"${{FAKE_SOPEN_HOLD:-}}\" ]; then while read -r _; do :; done; fi\n\
                 exit \"${{FAKE_SOPEN_EXIT:-0}}\"\n",
                dir = dir.display(),
                sleep = sleep.display()
            ),
        );
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        std::fs::write(dir.join("linger"), b"").unwrap();
        Self { dir, path, sopen }
    }

    fn lines(&self, name: &str) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(self.dir.join(name)).ok()?;
        Some(text.lines().map(str::to_string).collect())
    }

    /// The arguments of the call that ran sopen on the target (`None`: ssh was not run).
    fn argv(&self) -> Option<Vec<String>> {
        self.lines("argv")
    }

    /// The arguments the target's sopen got (`None`: it did not run).
    fn sopen_argv(&self) -> Option<Vec<String>> {
        self.lines("sopen-argv")
    }

    fn forget(&self) {
        for name in ["argv", "sopen-argv"] {
            let _ = std::fs::remove_file(self.dir.join(name));
        }
    }

    fn connection(&self) -> Vec<String> {
        let mut args = vec!["-S".to_string(), CONTROL_PATH.to_string()];
        for opt in [
            "ControlMaster=auto",
            "ControlPersist=60s",
            "ServerAliveInterval=10",
            "ServerAliveCountMax=3",
            "ConnectTimeout=15",
        ] {
            args.extend(["-o".to_string(), opt.to_string()]);
        }
        args
    }
}

impl Drop for FakeSsh {
    /// A lingering stand-in ends within a second, signalled by nobody.
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.dir.join("linger"));
    }
}

/// `'word'` — the target's words are single-quoted (spec §4a).
fn q(word: &str) -> String {
    format!("'{word}'")
}

fn usage_lines(home: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(home.join("state/usage.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn target_runs_sopen_there_over_ssh_and_keeps_its_exit_code() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let bin = ssh.sopen.to_str().unwrap();
    let source = format!("{HOST}:/tmp/a b.png");
    let out = sopen(
        tmp.path(),
        &["--target", HOST, &source],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", bin),
            ("FAKE_SOPEN_EXIT", "3"),
        ],
    );
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let argv = ssh.argv().expect("ssh ran");
    let mut want = ssh.connection();
    // No terminal here (stdin is not one), so none there, and no input either; a RemoteCommand
    // in ~/.ssh/config is overridden.
    want.extend(
        [
            "-T",
            "-n",
            "-o",
            "RemoteCommand=none",
            "-o",
            "LogLevel=ERROR",
            HOST,
            "--",
        ]
        .map(String::from),
    );
    assert_eq!(argv[..want.len()], want[..], "{argv:#?}");
    let words = &argv[want.len()..];
    let hook = format!("SOPEN_TARGET_BIN={bin}");
    assert_eq!(
        words[..5],
        ["exec".to_string(), q("env"), q(&hook), q("sh"), q("-c")],
        "{words:#?}"
    );
    // The file is on the target itself: its path there, opened there with --here.
    assert_eq!(ssh.sopen_argv().unwrap(), ["--here", "--", "/tmp/a b.png"]);
    // HOST refused a write: a conflict in this machine's log too.
    let log = usage_lines(tmp.path());
    assert_eq!(log[0]["forwarded"], true);
    assert_eq!(log[0]["conflict"], true);
    assert_eq!(log[0]["ext"], "png");
    assert_eq!(log[0]["ok"], false, "exit 3 is not ok");

    // Quotes, backslashes, `$`, spaces and non-ASCII arrive as typed.
    let odd = r#"/tmp/it's a $HOME \x "y" 한글.png"#;
    let out = sopen(
        tmp.path(),
        &["--target", HOST, &format!("{HOST}:{odd}")],
        &[("PATH", &ssh.path), ("SOPEN_TARGET_BIN", bin)],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(ssh.sopen_argv().unwrap(), ["--here", "--", odd]);

    // A local file is fetched by the target from this machine; hooks travel, local paths stay.
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1]).unwrap();
    let out = sopen(
        tmp.path(),
        &[
            "--target",
            HOST,
            "--app",
            "Hex Fiend",
            blob.to_str().unwrap(),
        ],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", bin),
            ("SOPEN_LOG", "debug"),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let short = sopen::forward::short_hostname().expect("this machine has a host name");
    let real = std::fs::canonicalize(&blob).unwrap();
    assert_eq!(
        ssh.sopen_argv().unwrap(),
        [
            "--here",
            "--app",
            "Hex Fiend",
            "--",
            &format!("{short}:{}", real.display())
        ]
    );
    let argv = ssh.argv().unwrap();
    let at = argv.iter().position(|a| a == "--").unwrap();
    assert_eq!(
        argv[at + 1..at + 5],
        ["exec".to_string(), q("env"), q("SOPEN_LOG=debug"), q(&hook)]
    );
    // `--app` waits for Enter on this side's input: no `-n`.
    let n = ssh.connection().len();
    assert_eq!(argv[n..n + 2], ["-T", "-o"], "{argv:#?}");

    // `--hex` travels to the target's sopen, with the dialog's hooks.
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "--hex", &format!("{HOST}:/tmp/a.bin")],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", bin),
            ("SOPEN_CHOICE", "save"),
            ("SOPEN_SAVE_TO", "/tmp/sopen-receipts/a.bin"),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        ssh.sopen_argv().unwrap(),
        ["--here", "--hex", "--", "/tmp/a.bin"]
    );
    let argv = ssh.argv().unwrap();
    for hook in [
        "SOPEN_CHOICE=save",
        "SOPEN_SAVE_TO=/tmp/sopen-receipts/a.bin",
    ] {
        assert!(argv.contains(&q(hook)), "{hook}: {argv:#?}");
    }
    assert!(
        !argv.iter().any(|a| a.contains("SOPEN_CACHE_DIR")),
        "{argv:#?}"
    );

    // A missing local file is the same error as a local open, and nothing is run.
    ssh.forget();
    let missing = tmp.path().join("nope.txt");
    let out = sopen(
        tmp.path(),
        &["--target", HOST, missing.to_str().unwrap()],
        &[("PATH", &ssh.path), ("SOPEN_TARGET_BIN", bin)],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("no such file"),
        "{}",
        text(&out.stderr)
    );
    assert!(ssh.argv().is_none());
    let log = std::fs::read_to_string(tmp.path().join("state/usage.jsonl")).unwrap();
    assert!(!log.contains(HOST), "{log}");
}

/// `--gui` on a forward (10 §7.3, T35; X2-gui), until XF: passed only when the owner gave it
/// (decided 2026-11-26) — whatever the kind, a hook keeping the run without a window included —
/// never with `--app` (a usage error) nor for an address (§11 rows 1 and 4). Without it a run is
/// today's, HOST picking by kind; the kinds a sender sees are `seen_kind`'s, tested in the
/// binary, for XF's automatic `--gui`.
#[test]
fn a_target_run_passes_gui_only_when_given() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let bin = ssh.sopen.to_str().unwrap();
    let short = sopen::forward::short_hostname().expect("this machine has a host name");
    std::fs::create_dir(tmp.path().join("dir")).unwrap();
    std::fs::write(tmp.path().join("notes.txt"), "text\n").unwrap();
    std::fs::write(tmp.path().join("blob"), [0u8, 1, 2, 0]).unwrap();
    std::fs::write(tmp.path().join("a.mp3"), b"").unwrap();
    let path = |name: &str| tmp.path().join(name).to_str().unwrap().to_string();
    let there = |name: &str| {
        let real = std::fs::canonicalize(tmp.path().join(name)).unwrap();
        format!("{short}:{}", real.display())
    };
    let ran = |args: &[&str], hook: (&str, &str)| -> Vec<String> {
        ssh.forget();
        let args: Vec<&str> = ["--target", HOST]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        let out = sopen(
            tmp.path(),
            &args,
            &[("PATH", &ssh.path), ("SOPEN_TARGET_BIN", bin), hook],
        );
        assert!(
            out.status.success(),
            "{args:?} {hook:?}: {}",
            text(&out.stderr)
        );
        ssh.sopen_argv().expect("sopen ran on the target")
    };
    let plain = ("SOPEN_EDITOR_WAIT", "3");
    let with = |gui: bool, source: &str| -> Vec<String> {
        let mut want = vec!["--here".to_string()];
        if gui {
            want.push("--gui".to_string());
        }
        want.extend(["--".to_string(), source.to_string()]);
        want
    };
    let image = format!("{HOST}:/srv/img.png");
    // No kind brings it: a folder, an image, an mp3, a binary, text, a name that decides nothing.
    for (source, as_there) in [
        (path("dir"), there("dir")),
        (path("a.mp3"), there("a.mp3")),
        (path("blob"), there("blob")),
        (path("notes.txt"), there("notes.txt")),
        (image.clone(), "/srv/img.png".to_string()),
        (format!("{HOST}:/srv/data"), "/srv/data".to_string()),
    ] {
        assert_eq!(ran(&[&source], plain), with(false, &as_there), "{source}");
        assert_eq!(
            ran(&["--gui", &source], plain),
            with(true, &as_there),
            "{source}"
        );
    }
    // Nor `--hex`, nor a hook — the owner's `--gui` goes with any of them.
    assert_eq!(
        ran(&["--hex", &image], plain),
        ["--here", "--hex", "--", "/srv/img.png"]
    );
    assert_eq!(
        ran(&["--gui", "--hex", &image], plain),
        ["--here", "--gui", "--hex", "--", "/srv/img.png"]
    );
    for hook in [
        ("SOPEN_LIST", "1"),
        ("SOPEN_AUTOSAVE", "1"),
        ("SOPEN_SCREENSHOT", "/tmp/shot.png"),
    ] {
        assert_eq!(
            ran(&[&image], hook),
            with(false, "/srv/img.png"),
            "{hook:?}"
        );
        assert_eq!(
            ran(&["--gui", &image], hook),
            with(true, "/srv/img.png"),
            "{hook:?}"
        );
    }
    // `--app` never; with `--gui` it is a usage error.
    assert_eq!(
        ran(&["--app", "X", &path("blob")], plain),
        ["--here", "--app", "X", "--", &there("blob")]
    );
    ssh.forget();
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "--gui", "--app", "X", &path("blob")],
        &[("PATH", &ssh.path), ("SOPEN_TARGET_BIN", bin)],
    );
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(ssh.argv().is_none(), "ssh ran");
    // An address never: the owner's `--gui` stays here.
    let (browser, _) = stand_in_browser(tmp.path());
    let url = "https://example.com/a";
    ssh.forget();
    let out = sopen(
        tmp.path(),
        &["--gui", "--target", HOST, "--browser", url],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", bin),
            ("SOPEN_BROWSER", browser.to_str().unwrap()),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        ssh.sopen_argv().unwrap(),
        ["--here", "--browser", "--", url]
    );
}

/// The line sopen says when the target's sopen does not know `--gui` (X2-gui).
fn older_line() -> String {
    format!("sopen: sopen on {HOST} is older and does not know --gui; running it there again without it")
}

/// A target whose sopen predates `--gui` (X2-gui): clap there refuses it (exit 2, its line) before
/// anything runs, so the same run goes once more without it, and one line says why; HOST's exit
/// code is then the run's.
#[test]
fn an_older_sopen_on_the_target_gets_the_run_again_without_gui() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let dir = tmp.path().join("dir");
    std::fs::create_dir(&dir).unwrap();
    let out = sopen(
        tmp.path(),
        &[
            "--target",
            HOST,
            "--gui",
            "--hex",
            &format!("{HOST}:/srv/a.bin"),
        ],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", ssh.sopen.to_str().unwrap()),
            ("FAKE_SOPEN_UNKNOWN", "--gui"),
            ("FAKE_SOPEN_EXIT", "3"),
        ],
    );
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let calls = ssh_calls(&ssh);
    assert_eq!(calls.len(), 2, "{calls:#?}");
    // The first run asked for the window, the second is the same run without that one word.
    assert!(calls[0].contains(&q("--gui")), "{:#?}", calls[0]);
    let without: Vec<String> = calls[0]
        .iter()
        .filter(|w| *w != &q("--gui"))
        .cloned()
        .collect();
    assert_eq!(calls[1], without);
    assert_eq!(
        ssh.sopen_argv().unwrap(),
        ["--here", "--hex", "--", "/srv/a.bin"]
    );
    // HOST's own lines pass as they came; then sopen's one line.
    let err = text(&out.stderr);
    assert!(
        err.starts_with("error: unexpected argument '--gui' found\n"),
        "{err}"
    );
    assert_eq!(err.lines().last(), Some(older_line().as_str()), "{err}");
    assert_eq!(err.matches(&older_line()).count(), 1, "{err}");
    let log = usage_lines(tmp.path());
    assert_eq!(log.len(), 1, "one run in the log");
    assert_eq!(log[0]["conflict"], true);

    // A folder there: the same, with exit 0.
    ssh.forget();
    let _ = std::fs::remove_file(ssh.dir.join("calls"));
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "--gui", dir.to_str().unwrap()],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", ssh.sopen.to_str().unwrap()),
            ("FAKE_SOPEN_UNKNOWN", "--gui"),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(ssh_calls(&ssh).len(), 2);
    let short = sopen::forward::short_hostname().expect("this machine has a host name");
    let real = std::fs::canonicalize(&dir).unwrap();
    assert_eq!(
        ssh.sopen_argv().unwrap(),
        ["--here", "--", &format!("{short}:{}", real.display())]
    );
    assert!(text(&out.stderr).ends_with(&format!("{}\n", older_line())));
}

/// Any other exit 2 from the target is its answer as it is, never retried: clap's line for
/// another flag (a sopen older still, without `--here`), or a usage error without that line.
#[test]
fn another_usage_error_on_the_target_is_not_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let source = format!("{HOST}:/srv/a.png");
    for (env, line) in [
        (
            ("FAKE_SOPEN_UNKNOWN", "--here"),
            Some("error: unexpected argument '--here' found"),
        ),
        (("FAKE_SOPEN_EXIT", "2"), None),
    ] {
        let _ = std::fs::remove_file(ssh.dir.join("calls"));
        let out = sopen(
            tmp.path(),
            &["--target", HOST, "--gui", &source],
            &[
                ("PATH", &ssh.path),
                ("SOPEN_TARGET_BIN", ssh.sopen.to_str().unwrap()),
                env,
            ],
        );
        assert_eq!(out.status.code(), Some(2), "{env:?}: {}", text(&out.stderr));
        let calls = ssh_calls(&ssh);
        assert_eq!(calls.len(), 1, "{env:?}: {calls:#?}");
        assert!(calls[0].contains(&q("--gui")), "{:#?}", calls[0]);
        let err = text(&out.stderr);
        assert!(!err.contains("is older"), "{env:?}: {err}");
        if let Some(line) = line {
            assert!(err.starts_with(&format!("{line}\n")), "{err}");
        }
    }
}

/// The run is made again only on evidence that HOST's sopen refused `--gui` before it did
/// anything (X2-gui, 2026-11-26): exit 2, clap's line the first HOST wrote on its stderr (blank
/// lines and colours aside), nothing on its stdout. A sopen that does something first and says so
/// — a line on its stdout, or another line on its stderr before clap's — then exits 2 with that
/// line is HOST's answer as it is: run once, its side effect once.
#[test]
fn a_target_that_did_something_before_the_line_is_not_run_again() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let ran = tmp.path().join("ran");
    let wrapper = tmp.path().join("wrapper-sopen");
    let clap = "error: unexpected argument '--gui' found";
    for (said, retried) in [
        (
            format!("printf 'wrote it\\n'; printf \"\\n{clap}\\n\" >&2"),
            false,
        ),
        (format!("printf \"fetching a.png\\n{clap}\\n\" >&2"), false),
        (
            format!("printf \"\\n\\n{clap}\\n\\nUsage: sopen\\n\" >&2"),
            true,
        ),
    ] {
        let _ = std::fs::remove_file(&ran);
        let _ = std::fs::remove_file(ssh.dir.join("calls"));
        // On the second run (no `--gui`) it opens as a newer sopen would: exit 0.
        write_stub(
            &wrapper,
            format!(
                "#!/bin/sh\nprintf 'x\\n' >> '{ran}'\n\
                 for a in \"$@\"; do if [ \"$a\" = --gui ]; then {said}; exit 2; fi; done\nexit 0\n",
                ran = ran.display()
            ),
        );
        let out = sopen(
            tmp.path(),
            &["--target", HOST, "--gui", &format!("{HOST}:/srv/dir")],
            &[
                ("PATH", &ssh.path),
                ("SOPEN_TARGET_BIN", wrapper.to_str().unwrap()),
            ],
        );
        let err = text(&out.stderr);
        let runs = std::fs::read_to_string(&ran).unwrap().lines().count();
        let calls = ssh_calls(&ssh).len();
        if retried {
            assert_eq!(out.status.code(), Some(0), "{said}: {err}");
            assert_eq!((calls, runs), (2, 2), "{said}: {err}");
            assert!(err.ends_with(&format!("{}\n", older_line())), "{err}");
        } else {
            assert_eq!(out.status.code(), Some(2), "{said}: {err}");
            assert_eq!((calls, runs), (1, 1), "{said}: {err}");
            assert!(!err.contains("is older"), "{said}: {err}");
            assert!(err.contains(clap), "{said}: {err}");
        }
    }
}

/// HOST's sopen given `--gui` with no display there says §7.1's line; this side passes it on as
/// it came, through the stream it watches, and leaves with HOST's exit 1 — no retry.
#[test]
fn hosts_no_display_line_passes_as_it_came() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let line =
        "sopen: no display here — sopen config target <host>, or --target, opens the window \
                on another machine";
    let wrapper = tmp.path().join("no-display-sopen");
    write_stub(
        &wrapper,
        format!("#!/bin/sh\nprintf '%s\\n' '{line}' >&2\nexit 1\n"),
    );
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "--gui", &format!("{HOST}:/srv/dir")],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", wrapper.to_str().unwrap()),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stderr), format!("{line}\n"));
    assert_eq!(ssh_calls(&ssh).len(), 1);
}

/// `--gui` asks for the window where SOURCE opens; here, with no display, that is §7.1's line and
/// exit 1 (10 §11 row 2) before anything is read.
#[cfg(target_os = "linux")]
#[test]
fn gui_with_no_display_here_is_its_line_and_exit_1() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("dir");
    std::fs::create_dir(&dir).unwrap();
    let mut cmd = sopen_command(tmp.path());
    cmd.args(["--gui", "--here"])
        .arg(&dir)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    let out = finished(cmd, "sopen --gui without a display");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stderr),
        "sopen: no display here — sopen config target <host>, or --target, opens the window on \
         another machine\n"
    );
}

/// [`sopen`] with `input` on its standard input, which then ends.
fn sopen_fed(home: &Path, args: &[&str], env: &[(&str, &str)], input: &str) -> Output {
    let mut cmd = sopen_command(home);
    cmd.args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut guard = Reaped(Some(cmd.spawn().unwrap()));
    let child = guard.0.as_mut().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    // A sopen that refused before reading it all closes the pipe: that is no failure here.
    let _ = std::io::Write::write_all(&mut stdin, input.as_bytes());
    drop(stdin);
    let stdout = collected(child.stdout.take());
    let stderr = collected(child.stderr.take());
    let deadline = std::time::Instant::now() + RUN_LIMIT;
    let status = loop {
        if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "sopen {args:?} did not end within {RUN_LIMIT:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    guard.0 = None;
    let left = || deadline.saturating_duration_since(std::time::Instant::now());
    Output {
        status,
        stdout: stdout.recv_timeout(left()).expect("stdout ended"),
        stderr: stderr.recv_timeout(left()).expect("stderr ended"),
    }
}

/// HOST's half of the switch (`--here --gui --state-stdin`, 10 §7.3, X2-host) refuses before any
/// window, exit 2 (§7.3's "too old for the switch, or a usage error") with one line and nothing
/// on its output: a newer state than it reads (§7.4's line), a state of another host than the
/// folder's, no state, a file, an address. A display is named on Linux, so the refusals, not
/// §7.1's no-display line, are what is seen; no window opens.
#[test]
fn hosts_half_of_the_switch_refuses_before_any_window() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(tmp.path()).unwrap().join("dir");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    let dir = dir.to_str().unwrap().to_string();
    let state = |v: u32, host: &str| {
        format!(
            "{{\"v\":{v},{host}\"panels\":[{{\"folder\":\"{dir}\"}},{{\"folder\":\"{dir}\"}}]}}\n"
        )
    };
    let display = [("DISPLAY", ":0")];
    let file = format!("{dir}/a.txt");
    for (source, input, line) in [
        (
            dir.clone(),
            state(6, ""),
            "sopen: the sender sent switch state v6; this sopen reads up to v5 — update one of \
             them\n"
                .to_string(),
        ),
        (
            dir.clone(),
            state(1, "\"host\":\"box\","),
            "sopen: the switch's state is of box, this window of this machine\n".to_string(),
        ),
        (
            dir.clone(),
            String::new(),
            "sopen: the input ended before the switch's state\n".to_string(),
        ),
        (
            file.clone(),
            state(1, ""),
            format!("sopen: --state-stdin opens a folder; {file} is not one\n"),
        ),
        (
            "http://127.0.0.1:9/".to_string(),
            state(1, ""),
            "sopen: --state-stdin opens a folder; http://127.0.0.1:9/ is an address\n".to_string(),
        ),
    ] {
        let args = ["--here", "--gui", "--state-stdin", "--", &source];
        let out = sopen_fed(tmp.path(), &args, &display, &input);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{source}: {}",
            text(&out.stderr)
        );
        assert_eq!(text(&out.stderr), line, "{source}");
        assert_eq!(text(&out.stdout), "", "{source}");
    }
    // Without `--here` and `--gui` it is not a command line sopen takes.
    let out = sopen_fed(
        tmp.path(),
        &["--state-stdin", "--", &dir],
        &display,
        &state(1, ""),
    );
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
}

#[test]
fn no_sopen_on_the_target_is_its_own_message_and_127() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "other:/x.png"],
        &[("PATH", &ssh.path)],
    );
    assert_eq!(out.status.code(), Some(127), "{}", text(&out.stderr));
    assert!(
        !ssh.dir.join("decoy-ran").exists(),
        "the target ran a sopen from this machine's PATH"
    );
    assert_eq!(
        text(&out.stderr),
        format!("sopen is not installed on {HOST} (brew install 2lab-ai/tap/sopen-preview)\n")
    );
    assert!(ssh.sopen_argv().is_none());
    // What was sent is the real list: the fake only pointed these elsewhere.
    let argv = ssh.argv().unwrap();
    for path in INSTALLED {
        assert!(argv.iter().any(|w| w.contains(path)), "{path} not sent");
    }
}

#[test]
fn here_and_target_together_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let out = sopen(
        tmp.path(),
        &["--here", "--target", HOST, "x:/a.png"],
        &[("PATH", &ssh.path)],
    );
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("cannot be used with"),
        "{}",
        text(&out.stderr)
    );
    assert!(ssh.argv().is_none(), "ssh ran");
}

#[test]
fn ssh_failing_is_could_not_reach() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "other:/x.png"],
        &[("PATH", &ssh.path), ("FAKE_SSH_EXIT", "255")],
    );
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert_eq!(err, format!("sopen: could not reach {HOST}\n"));
    // Another machine's file goes as it was typed.
    assert_eq!(ssh.argv().unwrap().last().unwrap(), &q("other:/x.png"));
    // The target's sopen stopped by a signal is said so — not "could not reach".
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "other:/x.png"],
        &[
            ("PATH", &ssh.path),
            ("SOPEN_TARGET_BIN", ssh.sopen.to_str().unwrap()),
            ("FAKE_SOPEN_SIGNAL", "TERM"),
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    // (The target's shell may report the signal on its own line first.)
    let err = text(&out.stderr);
    assert_eq!(
        err.lines().last(),
        Some(format!("sopen: sopen on {HOST} ended with status 143 (signal 15?)").as_str()),
        "{err}"
    );
    // A HOST that would read as an ssh option is refused before ssh runs.
    ssh.forget();
    let out = sopen(
        tmp.path(),
        &["--target=-oProxyCommand=x", "other:/x.png"],
        &[("PATH", &ssh.path)],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("--target: "),
        "{}",
        text(&out.stderr)
    );
    assert!(ssh.argv().is_none());
}

/// The destination ssh was asked for (`None`: ssh was not run).
fn destination(ssh: &FakeSsh) -> Option<String> {
    let argv = ssh.argv()?;
    let at = argv.iter().position(|a| a == "--")?;
    Some(argv[at - 1].clone())
}

#[test]
fn default_target_from_config_or_env_and_the_flags_beat_both() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let path = [("PATH", ssh.path.as_str()), ("FAKE_SSH_EXIT", "0")];
    let set = sopen(tmp.path(), &["config", "target", HOST], &path);
    assert!(set.status.success(), "{}", text(&set.stderr));
    let shown = sopen(tmp.path(), &["config"], &path);
    let config = tmp.path().join("config.toml");
    assert_eq!(
        text(&shown.stdout),
        format!("{}\ntarget = {HOST}\n", config.display())
    );

    // The config's target, with no flag.
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1]).unwrap();
    let out = sopen(tmp.path(), &["x:/a.mp3"], &path);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(destination(&ssh).as_deref(), Some(HOST));

    // SOPEN_TARGET comes before the config.
    let env = [
        ("PATH", ssh.path.as_str()),
        ("FAKE_SSH_EXIT", "0"),
        ("SOPEN_TARGET", "env-target"),
    ];
    let out = sopen(tmp.path(), &["x:/a.mp3"], &env);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(destination(&ssh).as_deref(), Some("env-target"));

    // --target comes before both.
    let out = sopen(tmp.path(), &["--target", "flag-target", "x:/a.mp3"], &env);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(destination(&ssh).as_deref(), Some("flag-target"));

    // --here beats both: opened here (its binary-file dialog, answered "cancel"), no ssh.
    ssh.forget();
    let here = [env.as_slice(), &[("SOPEN_CHOICE", "cancel")]].concat();
    let out = sopen(tmp.path(), &["--here", blob.to_str().unwrap()], &here);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("sopen: cancelled"),
        "{}",
        text(&out.stderr)
    );
    assert!(ssh.argv().is_none(), "ssh ran for --here");
    assert_eq!(usage_lines(tmp.path()).last().unwrap()["forwarded"], false);

    // Unset: back to this machine.
    let out = sopen(tmp.path(), &["config", "target", "--unset"], &path);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "");
    let shown = sopen(tmp.path(), &["config"], &path);
    assert!(text(&shown.stdout).ends_with("target is not set\n"));
    let here = [path.as_slice(), &[("SOPEN_CHOICE", "cancel")]].concat();
    let out = sopen(tmp.path(), &[blob.to_str().unwrap()], &here);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(ssh.argv().is_none(), "ssh ran with no target");
}

/// `sopen config fkeys` as the README and spec §4a show it (04 §6.2, K-F4's file half): it
/// writes `fkeys = "<word>"`, `sopen config` shows it once it is set, the target stays beside
/// it, and a word that is neither is refused with the file unchanged.
#[test]
fn config_fkeys_is_set_and_shown() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config.toml");
    let shown = sopen(tmp.path(), &["config"], &[]);
    assert_eq!(
        text(&shown.stdout),
        format!("{}\ntarget is not set\n", config.display()),
        "no fkeys line while the file does not set it"
    );
    let set = sopen(tmp.path(), &["config", "fkeys", "system"], &[]);
    assert!(set.status.success(), "{}", text(&set.stderr));
    assert_eq!(
        text(&set.stdout),
        format!("fkeys = system ({})\n", config.display())
    );
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        "fkeys = \"system\"\n"
    );
    let shown = sopen(tmp.path(), &["config"], &[]);
    assert_eq!(
        text(&shown.stdout),
        format!("{}\ntarget is not set\nfkeys = system\n", config.display())
    );
    let target = sopen(tmp.path(), &["config", "target", HOST], &[]);
    assert!(target.status.success(), "{}", text(&target.stderr));
    let set = sopen(tmp.path(), &["config", "fkeys", "function"], &[]);
    assert!(set.status.success(), "{}", text(&set.stderr));
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        format!("target = \"{HOST}\"\nfkeys = \"function\"\n")
    );
    let bad = sopen(tmp.path(), &["config", "fkeys", "media"], &[]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        format!("target = \"{HOST}\"\nfkeys = \"function\"\n")
    );
}

#[test]
fn an_unreadable_sopen_target_only_matters_without_a_flag() {
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1]).unwrap();
    let bad = std::ffi::OsStr::from_bytes(b"box\xff");
    let run = |args: &[&str]| {
        sopen_command(tmp.path())
            .args(args)
            .env("PATH", &ssh.path)
            .env("FAKE_SSH_EXIT", "0")
            .env("SOPEN_TARGET", bad)
            // A run here reaches the binary-file dialog: answered without a window.
            .env("SOPEN_CHOICE", "cancel")
            .output()
            .unwrap()
    };
    let out = run(&["--here", blob.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let out = run(&["--target", HOST, "x:/a.mp3"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(destination(&ssh).as_deref(), Some(HOST));
    let out = run(&[blob.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        "sopen: SOPEN_TARGET is not valid UTF-8\n"
    );
}

/// A 4 s sine WAV at `path`, or `false` when there is no ffmpeg (a failure under
/// `SOPEN_REQUIRE_FFMPEG`).
fn sine_wav(path: &Path) -> bool {
    let ffmpeg = std::env::var("SOPEN_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let generated = Command::new(&ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=4"])
        .arg(path)
        .status();
    match generated {
        Ok(s) if s.success() => true,
        _ if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
            panic!("SOPEN_REQUIRE_FFMPEG is set but ffmpeg did not run")
        }
        _ => false,
    }
}

#[test]
fn a_broken_config_is_an_error_where_it_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config.toml");
    std::fs::write(&config, "target = \"box\"\ncolour = \"red\"\n").unwrap();
    let blob = tmp.path().join("blob.bin");
    std::fs::write(&blob, [0u8, 1]).unwrap();
    let out = sopen(tmp.path(), &[blob.to_str().unwrap()], &[]);
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert!(
        err.starts_with(&format!("sopen: {}: line 2: ", config.display())),
        "{err}"
    );
    assert!(err.contains("colour"), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
    let shown = sopen(tmp.path(), &["config"], &[]);
    assert_eq!(shown.status.code(), Some(1));
    let set = sopen(tmp.path(), &["config", "target", "other"], &[]);
    assert_eq!(
        set.status.code(),
        Some(1),
        "a file sopen cannot read is not replaced"
    );
    assert!(std::fs::read_to_string(&config).unwrap().contains("colour"));
    let bad = sopen(tmp.path(), &["config", "target", "a b"], &[]);
    assert_eq!(bad.status.code(), Some(1));

    // Not consulted, so not in the way: --here, and cut.
    let out = sopen(
        tmp.path(),
        &["--here", blob.to_str().unwrap()],
        &[("SOPEN_CHOICE", "cancel")],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let wav = tmp.path().join("a.wav");
    if !sine_wav(&wav) {
        eprintln!("skipping the cut under a broken config: ffmpeg not available");
        return;
    }
    let out = sopen(
        tmp.path(),
        &["cut", wav.to_str().unwrap(), "1", "0:03"],
        &[],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).trim().ends_with("/a.cut-1-3.wav"));
}

/// The separation model's credit (its authors ask for it) travels with a binary that separates,
/// next to the font's, in `--version` and the long help (spec §7a).
#[test]
fn version_and_help_credit_the_separation_model() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [&["--version"][..], &["--help"][..]] {
        let said = text(&sopen(tmp.path(), args, &[]).stdout);
        let credited = said.lines().any(|l| l.trim() == sopen::stems::CREDIT);
        assert_eq!(credited, cfg!(feature = "stems"), "{args:?}: {said}");
    }
}

/// `path` decoded to f32 samples (its own channels and rate), by ffmpeg.
fn samples(path: &Path) -> Vec<f32> {
    let ffmpeg = std::env::var("SOPEN_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let out = Command::new(&ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-f", "f32le", "-c:a", "pcm_f32le", "-"])
        .output()
        .unwrap();
    assert!(out.status.success(), "decoding {}", path.display());
    out.stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

/// How voice + music compare with what they must add up to (the model's music is its window
/// minus the voice): the source, or for more than two channels its stereo downmix.
#[derive(Debug)]
struct StemsCheck {
    /// The level of voice + music against the reference's, dB.
    level_db: f64,
    /// Where voice + music lines up best with the reference, in frames (searched ±32).
    lag: isize,
    /// Reference over (reference − voice − music), dB, at lag 0.
    reconstruction_db: f64,
}

/// [`StemsCheck`] of `voice` and `music` against `reference` (all interleaved, `channels` per
/// frame). Each stem must be at least as long as the reference and at most `tail` frames longer:
/// 0 for PCM, one codec frame for a lossy codec, whose encoder pads the end.
fn check_stems(
    reference: &[f32],
    voice: &[f32],
    music: &[f32],
    channels: usize,
    tail: usize,
) -> StemsCheck {
    for (name, stem) in [("voice", voice), ("music", music)] {
        let (got, want) = (stem.len() / channels, reference.len() / channels);
        assert!(
            (want..=want + tail).contains(&got),
            "the {name} is {got} frames, the reference {want} (allowed: up to {tail} more)"
        );
    }
    let n = reference.len().min(voice.len()).min(music.len());
    let both: Vec<f64> = (0..n).map(|i| f64::from(voice[i] + music[i])).collect();
    let r: Vec<f64> = reference[..n].iter().map(|&x| f64::from(x)).collect();
    let energy = |x: &[f64]| x.iter().map(|v| v * v).sum::<f64>();
    let window = n.min(96_000 * channels);
    let lag = (-32isize..=32)
        .max_by(|&a, &b| {
            let corr = |l: isize| -> f64 {
                let shift = l * channels as isize;
                (0..window)
                    .filter_map(|i| {
                        let j = i as isize + shift;
                        (0..n as isize)
                            .contains(&j)
                            .then(|| r[i] * both[j as usize])
                    })
                    .sum()
            };
            corr(a).total_cmp(&corr(b))
        })
        .unwrap();
    let error: Vec<f64> = r.iter().zip(&both).map(|(a, b)| a - b).collect();
    StemsCheck {
        level_db: 10.0 * (energy(&both) / energy(&r)).log10(),
        lag,
        reconstruction_db: 10.0 * (energy(&r) / energy(&error).max(1e-30)).log10(),
    }
}

/// The length check: a stem may be longer than the reference by up to `tail` frames (a lossy
/// encoder pads its last frame), never shorter — a short one would be compared on its prefix
/// alone.
#[test]
fn check_stems_takes_a_padded_stem_but_not_a_short_one() {
    let reference = vec![0.5f32; 2 * 4096];
    let padded = vec![0.25f32; 2 * (4096 + 1024)];
    let check = check_stems(&reference, &padded, &padded, 2, 1024);
    assert_eq!(check.lag, 0, "{check:?}");
    for (stem, why) in [
        (vec![0.25f32; 2 * (4096 - 1)], "one frame short"),
        (
            vec![0.25f32; 2 * (4096 + 1025)],
            "a frame and one sample over",
        ),
    ] {
        let refused =
            std::panic::catch_unwind(|| check_stems(&reference, &stem, &padded, 2, 1024)).is_err();
        assert!(refused, "{why} was taken");
    }
}

/// [`check_stems`] against the source file itself.
fn check_stems_of(
    src: &Path,
    voice: &Path,
    music: &Path,
    channels: usize,
    tail: usize,
) -> StemsCheck {
    check_stems(
        &samples(src),
        &samples(voice),
        &samples(music),
        channels,
        tail,
    )
}

/// One separation at a time in this test binary: each holds 2–4 GB, and CI's macOS runner has 7.
static SEPARATING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The model `SOPEN_STEMS_MODEL` names (CI downloads it) and the turn to use it, or `None` with
/// the reason printed; `SOPEN_REQUIRE_STEMS=1` (CI) makes a missing one a failure.
fn stems_model() -> Option<(String, std::sync::MutexGuard<'static, ()>)> {
    match std::env::var("SOPEN_STEMS_MODEL") {
        Ok(path) if Path::new(&path).is_file() => {
            Some((path, SEPARATING.lock().unwrap_or_else(|e| e.into_inner())))
        }
        _ if std::env::var_os("SOPEN_REQUIRE_STEMS").is_some() => {
            panic!("SOPEN_REQUIRE_STEMS is set but SOPEN_STEMS_MODEL names no file")
        }
        _ => {
            eprintln!("skipping: SOPEN_STEMS_MODEL names no model");
            None
        }
    }
}

/// `sopen stems` is `sopen cut`'s shape: SOURCE is required, it never forwards, and a model
/// that is not there is one line naming where it was looked for — before anything is read.
#[test]
fn stems_argument_errors_are_one_line_each() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        &["stems"][..],
        &["stems", "a.mp3", "b.mp3"],
        &["--target", "box", "stems", "a.mp3"],
        &["--here", "stems", "a.mp3"],
        &["stems", "a.mp3", "--no-such-flag"],
    ] {
        let out = sopen(tmp.path(), args, &[]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
    let missing = tmp.path().join("no-model.onnx");
    let wav = tmp.path().join("a.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let out = sopen(
        tmp.path(),
        &["stems", wav.to_str().unwrap()],
        &[("SOPEN_STEMS_MODEL", missing.to_str().unwrap())],
    );
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert_eq!(err.lines().count(), 1, "{err}");
    if cfg!(feature = "stems") {
        if which("ffmpeg").is_none() && std::env::var_os("SOPEN_FFMPEG").is_none() {
            return eprintln!("skipping the model error: no ffmpeg");
        }
        assert!(err.contains(&missing.display().to_string()), "{err}");
        assert!(err.contains("SOPEN_STEMS_MODEL"), "{err}");
    } else {
        assert!(
            err.contains("built without voice/music separation"),
            "{err}"
        );
    }
    let logged = usage_lines(tmp.path());
    let last = logged.last().unwrap();
    assert_eq!(last["action"], "stems");
    assert_eq!(last["ok"], false);
}

/// The window's child removes its work folder if its parent goes, so the folder must be the
/// empty one the parent made: anything else is refused before stdin is even read.
#[test]
fn the_child_flags_need_an_empty_work_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let full = tmp.path().join("full");
    std::fs::create_dir(&full).unwrap();
    std::fs::write(full.join("keep.txt"), "mine").unwrap();
    let file = tmp.path().join("a-file");
    std::fs::write(&file, "mine").unwrap();
    for work in [&full, &file, &tmp.path().join("missing")] {
        let out = sopen(
            tmp.path(),
            &[
                "stems",
                "--work-dir",
                work.to_str().unwrap(),
                "--wait-to-publish",
                "--",
                "a.mp3",
            ],
            &[],
        );
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        if cfg!(feature = "stems") {
            assert!(
                text(&out.stderr).contains("is not an empty folder"),
                "{}",
                text(&out.stderr)
            );
        }
    }
    assert_eq!(
        std::fs::read_to_string(full.join("keep.txt")).unwrap(),
        "mine"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
}

/// With the model: what it refuses (a folder, a text file), then a real separation of a short
/// local WAV — two new files next to it, their paths printed voice first, progress lines on
/// stderr — and a second run that never overwrites them.
#[test]
fn stems_on_a_local_file_writes_two_siblings_and_never_overwrites() {
    if !cfg!(feature = "stems") {
        return;
    }
    let Some((model, _turn)) = stems_model() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let env = [("SOPEN_STEMS_MODEL", model.as_str())];
    let notes = tmp.path().join("notes.txt");
    std::fs::write(&notes, "hello").unwrap();
    let err = text(&sopen(tmp.path(), &["stems", notes.to_str().unwrap()], &env).stderr);
    assert!(
        err.contains("stems works on audio and video files"),
        "{err}"
    );
    let folder = tmp.path().join("music.mp3");
    std::fs::create_dir(&folder).unwrap();
    let err = text(&sopen(tmp.path(), &["stems", folder.to_str().unwrap()], &env).stderr);
    assert!(err.contains("is a directory"), "{err}");

    let wav = tmp.path().join("a.wav");
    let made = stems_fixture(
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=4",
            wav.to_str().unwrap(),
        ],
        "a 4 s mono tone",
    );
    if !made {
        return;
    }
    let out = sopen(tmp.path(), &["stems", wav.to_str().unwrap()], &env);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let printed = text(&out.stdout);
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(lines.len(), 2, "{printed}");
    assert!(lines[0].ends_with("/a.voice.wav"), "{printed}");
    assert!(lines[1].ends_with("/a.music.wav"), "{printed}");
    assert!(lines.iter().all(|l| Path::new(l).is_file()), "{printed}");
    // A mono 16-bit source: the stems are mono 16-bit, as long as it, at its level.
    let check = check_stems_of(&wav, Path::new(lines[0]), Path::new(lines[1]), 1, 0);
    assert!(check.level_db.abs() < 0.1, "{check:?}");
    assert_eq!(check.lag, 0, "{check:?}");
    let progress: Vec<_> = text(&out.stderr)
        .lines()
        .filter_map(sopen::stems::PieceProgress::parse)
        .collect();
    assert_eq!(
        progress
            .iter()
            .map(|p| (p.done, p.total))
            .collect::<Vec<_>>(),
        [(0, 1), (1, 1)],
        "{}",
        text(&out.stderr)
    );
    // The first stems as they are: bytes, inode, modification time.
    let snapshot = |name: &str| {
        use std::os::unix::fs::MetadataExt;
        let path = tmp.path().join(name);
        let meta = std::fs::symlink_metadata(&path).unwrap();
        (
            std::fs::read(&path).unwrap(),
            meta.ino(),
            meta.mtime(),
            meta.mtime_nsec(),
        )
    };
    let first = [snapshot("a.voice.wav"), snapshot("a.music.wav")];
    // Names taken unevenly: the pair gets the first number free for both, never a mismatched
    // `a.voice-1` + `a.music-3`.
    for taken in ["a.music-1.wav", "a.music-2.wav"] {
        std::fs::write(tmp.path().join(taken), "someone else's").unwrap();
    }
    let again = sopen(tmp.path(), &["stems", wav.to_str().unwrap()], &env);
    assert!(again.status.success(), "{}", text(&again.stderr));
    let printed = text(&again.stdout);
    assert!(printed.contains("/a.voice-3.wav\n"), "{printed}");
    assert!(printed.contains("/a.music-3.wav\n"), "{printed}");
    assert!(tmp.path().join("a.voice-3.wav").is_file());
    assert!(tmp.path().join("a.music-3.wav").is_file());
    assert!(!tmp.path().join("a.voice-1.wav").exists());
    for taken in ["a.music-1.wav", "a.music-2.wav"] {
        assert_eq!(
            std::fs::read_to_string(tmp.path().join(taken)).unwrap(),
            "someone else's"
        );
    }
    assert!(
        first == [snapshot("a.voice.wav"), snapshot("a.music.wav")],
        "the first stems were touched"
    );
    let logged = usage_lines(tmp.path());
    let last = logged.last().unwrap();
    assert_eq!(
        (last["action"].as_str(), last["ok"].as_bool()),
        (Some("stems"), Some(true))
    );
    assert_eq!(last["kind"], "audio");
}

/// Makes a separation fixture with `ffmpeg <args>`: `true` when made. When it cannot be made it
/// is a skip (`false`, the reason printed) — unless the tests are required
/// (`SOPEN_REQUIRE_FFMPEG` or `SOPEN_REQUIRE_STEMS`, as in CI), where it is a failure that shows
/// what ffmpeg said.
fn stems_fixture(args: &[&str], what: &str) -> bool {
    let ffmpeg = std::env::var("SOPEN_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let required = ["SOPEN_REQUIRE_FFMPEG", "SOPEN_REQUIRE_STEMS"]
        .iter()
        .any(|k| std::env::var_os(k).is_some());
    fixture_with(&ffmpeg, args, what, required)
}

fn fixture_with(ffmpeg: &str, args: &[&str], what: &str, required: bool) -> bool {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .output();
    let why = match out {
        Ok(out) if out.status.success() => return true,
        Ok(out) => format!(
            "{ffmpeg} exited with {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => format!("cannot run {ffmpeg}: {e}"),
    };
    if required {
        panic!("cannot make {what} (the separation tests are required): {why}");
    }
    eprintln!("skipping: cannot make {what}: {why}");
    false
}

/// `path`: `seconds` of a 220 Hz tone, stereo 44.1 kHz WAV ([`stems_fixture`]).
fn tone_wav(path: &Path, seconds: u32) -> bool {
    let tone = format!("sine=frequency=220:duration={seconds}");
    let path = path.to_str().unwrap();
    stems_fixture(
        &["-f", "lavfi", "-i", &tone, "-ac", "2", path],
        &format!("a {seconds} s tone"),
    )
}

/// A fixture ffmpeg cannot make fails the required tests with what ffmpeg said, and is a skip
/// otherwise.
#[test]
fn a_fixture_ffmpeg_cannot_make_fails_required_runs_with_its_stderr() {
    let tmp = tempfile::tempdir().unwrap();
    let fake = tmp.path().join("ffmpeg");
    write_stub(&fake, "#!/bin/sh\necho 'boom: no lavfi here' >&2\nexit 1\n");
    let fake = fake.to_str().unwrap();
    // Not required: a skip.
    assert!(!fixture_with(fake, &["x"], "a tone", false));
    let required = std::panic::catch_unwind(|| fixture_with(fake, &["x"], "a tone", true));
    let message = required
        .unwrap_err()
        .downcast::<String>()
        .map(|m| *m)
        .unwrap_or_default();
    assert!(message.contains("cannot make a tone"), "{message}");
    assert!(message.contains("boom: no lavfi here"), "{message}");
}

/// The child's stderr, line by line, from a thread that reads it to its end (so the child never
/// blocks on a full pipe).
fn stderr_lines(stderr: impl std::io::Read + Send + 'static) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
        {
            let _ = tx.send(line);
        }
    });
    rx
}

/// Every line still to come from `lines`, up to the end of the stream (the reader thread may
/// still be passing on the last ones when the child has exited); at most 30 s.
fn rest_of(lines: &std::sync::mpsc::Receiver<String>) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut rest = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match lines.recv_timeout(left) {
            Ok(line) => rest.push(line),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return rest,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                panic!("the child's stderr stayed open; so far: {rest:?}")
            }
        }
    }
}

/// Kills `child`'s process group (it leads one) and reaps it.
fn kill_group(child: &mut std::process::Child) {
    // SAFETY: a plain syscall on our own child's group; it is not reaped yet.
    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    let _ = child.wait();
}

/// The first line of `lines` that is `want` — within 120 s, else the child's group is killed
/// and the test fails with what it said.
fn wait_for_line(
    lines: &std::sync::mpsc::Receiver<String>,
    child: &mut std::process::Child,
    want: &dyn Fn(&str) -> bool,
    what: &str,
) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let mut said = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match lines.recv_timeout(left) {
            Ok(line) if want(&line) => return line,
            Ok(line) => said.push(line),
            Err(_) => {
                kill_group(child);
                panic!("no {what} line; the child said: {said:?}");
            }
        }
    }
}

fn first_progress(
    lines: &std::sync::mpsc::Receiver<String>,
    child: &mut std::process::Child,
) -> sopen::stems::PieceProgress {
    let line = wait_for_line(
        lines,
        child,
        &|l| sopen::stems::PieceProgress::parse(l).is_some(),
        "progress",
    );
    sopen::stems::PieceProgress::parse(&line).unwrap()
}

/// No process is left in the group `pgid` (within a few seconds: a killed grandchild is reaped by
/// init).
fn group_gone(pgid: u32) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        // SAFETY: signal 0 only asks whether the group has a member.
        let none = unsafe { libc::kill(-(pgid as i32), 0) } == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if none || std::time::Instant::now() > deadline {
            return none;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The window's way (spec §7a): the real `sopen stems` as a child — progress read back, the
/// ready line answered with the go-ahead, both stems published — and a second child cancelled
/// mid-separation: at once, its group (its ffmpeg children) gone, its work folder gone, nothing
/// published.
#[test]
fn the_real_child_publishes_on_the_go_ahead_and_cancels_cleanly() {
    if !cfg!(feature = "stems") {
        return;
    }
    let Some((model, _turn)) = stems_model() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let short = tmp.path().join("short.wav");
    if !tone_wav(&short, 4) {
        return;
    }
    let work_root = tmp.path().join("cache/.exports");
    let child = sopen::stems::spawn_child(
        sopen_command(tmp.path()),
        short.to_str().unwrap(),
        Some(Path::new(&model)),
        &work_root,
    )
    .unwrap();
    let work = child.work_dir().to_path_buf();
    let published = child.wait().unwrap();
    assert!(
        published.voice.ends_with("/short.voice.wav"),
        "{published:?}"
    );
    assert!(
        published.music.ends_with("/short.music.wav"),
        "{published:?}"
    );
    assert!(Path::new(&published.voice).is_file() && Path::new(&published.music).is_file());
    assert!(!work.exists());

    let long = tmp.path().join("long.wav");
    assert!(tone_wav(&long, 65));
    let mut child = sopen::stems::spawn_child(
        sopen_command(tmp.path()),
        long.to_str().unwrap(),
        Some(Path::new(&model)),
        &work_root,
    )
    .unwrap();
    let work = child.work_dir().to_path_buf();
    let pgid = child.id();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while child.progress().is_none() {
        assert!(child.poll().is_none(), "ended before separating");
        assert!(std::time::Instant::now() < deadline, "no progress line");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(child.progress().map(|p| (p.done, p.total)), Some((0, 3)));
    let asked = std::time::Instant::now();
    assert_eq!(child.cancel(), sopen::stems::Cancel::Cancelled);
    assert!(asked.elapsed() < std::time::Duration::from_secs(10));
    assert!(group_gone(pgid), "a process of the child's group survived");
    assert!(!work.exists());
    assert!(!tmp.path().join("long.voice.wav").exists());
    assert!(!tmp.path().join("long.music.wav").exists());
    assert!(child.wait().unwrap_err().to_string().contains("cancelled"));
}

/// The window's child whose parent goes away (its stdin ends) mid-separation stops at once: its
/// group killed, the parent's work folder removed, nothing published.
#[test]
fn the_real_child_stops_when_its_parent_goes() {
    if !cfg!(feature = "stems") {
        return;
    }
    let Some((model, _turn)) = stems_model() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let long = tmp.path().join("long.wav");
    if !tone_wav(&long, 65) {
        return;
    }
    let work = tmp.path().join("work");
    std::fs::create_dir(&work).unwrap();
    use std::os::unix::process::CommandExt;
    let mut child = sopen_command(tmp.path())
        .args([
            "stems",
            "--work-dir",
            work.to_str().unwrap(),
            "--wait-to-publish",
        ])
        .args(["--model", &model, "--", long.to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .process_group(0)
        .spawn()
        .unwrap();
    // Separating has begun: the first progress line (ONNX Runtime may say things before it).
    let lines = stderr_lines(child.stderr.take().unwrap());
    let first = first_progress(&lines, &mut child);
    assert_eq!((first.done, first.total), (0, 3));
    drop(child.stdin.take());
    let asked = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            asked.elapsed() < std::time::Duration::from_secs(10),
            "the child outlived its parent"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(!status.success());
    assert!(
        group_gone(child.id()),
        "a process of the child's group survived"
    );
    assert!(!work.exists(), "the parent's work folder is removed");
    assert!(!tmp.path().join("long.voice.wav").exists());
}

/// A video's stems are audio only, AAC in `.m4a`, at the source's rate and channel count (here
/// mono 48 kHz; the engine runs at 44.1 kHz stereo).
#[test]
fn stems_of_a_mono_48k_video_are_m4a_aac_mono_48k() {
    if !cfg!(feature = "stems") {
        return;
    }
    let Some((model, _turn)) = stems_model() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let clip = tmp.path().join("clip.mp4");
    let made = stems_fixture(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=25:duration=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:duration=4:sample_rate=48000",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-ac",
            "1",
            "-shortest",
            clip.to_str().unwrap(),
        ],
        "an H.264 + AAC (mono 48 kHz) clip",
    );
    if !made {
        return;
    }
    let out = sopen(
        tmp.path(),
        &["stems", clip.to_str().unwrap()],
        &[("SOPEN_STEMS_MODEL", model.as_str())],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let printed = text(&out.stdout);
    assert!(printed.ends_with("/clip.voice.m4a\n") || printed.contains("/clip.voice.m4a\n"));
    let ffprobe = std::env::var("SOPEN_FFPROBE").unwrap_or_else(|_| "ffprobe".into());
    for name in ["clip.voice.m4a", "clip.music.m4a"] {
        let probe = Command::new(&ffprobe)
            .args(["-v", "error", "-show_entries"])
            .args([
                "stream=codec_type,codec_name,channels,sample_rate",
                "-of",
                "json",
            ])
            .arg(tmp.path().join(name))
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
        let streams = v["streams"].as_array().unwrap();
        assert_eq!(streams.len(), 1, "{name}: {v}");
        let s = &streams[0];
        assert_eq!(s["codec_type"], "audio", "{name}");
        assert_eq!(s["codec_name"], "aac", "{name}");
        assert_eq!(s["channels"], 1, "{name}");
        assert_eq!(s["sample_rate"], "48000", "{name}");
    }
    // AAC both ways: as long as the source to within one AAC frame (1024 samples; the encoder
    // pads its end), lined up with it (lag 0), at its level.
    let check = check_stems_of(
        &clip,
        &tmp.path().join("clip.voice.m4a"),
        &tmp.path().join("clip.music.m4a"),
        1,
        1024,
    );
    assert_eq!(check.lag, 0, "{check:?}");
    assert!(check.level_db.abs() < 0.3, "{check:?}");
}

/// A 48 kHz source goes through the engine at 44.1 kHz and back: the stems still have exactly
/// the source's sample count at its own rate (a 192,512-frame source came back 192,513 frames
/// long — and in AAC, a whole frame longer), lined up with it, at its level.
#[test]
fn stems_of_a_48k_source_have_its_exact_length() {
    if !cfg!(feature = "stems") {
        return;
    }
    let Some((model, _turn)) = stems_model() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let wav = tmp.path().join("odd.wav");
    let made = stems_fixture(
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:sample_rate=48000",
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=c=pink:a=0.05:r=48000",
            "-filter_complex",
            "[0][1]amerge=inputs=2,atrim=end_sample=192512",
            "-c:a",
            "pcm_s16le",
            wav.to_str().unwrap(),
        ],
        "a 192,512-frame stereo 48 kHz WAV",
    );
    if !made {
        return;
    }
    let out = sopen(
        tmp.path(),
        &["stems", wav.to_str().unwrap()],
        &[("SOPEN_STEMS_MODEL", model.as_str())],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(samples(&wav).len(), 2 * 192_512, "the fixture");
    let check = check_stems_of(
        &wav,
        &tmp.path().join("odd.voice.wav"),
        &tmp.path().join("odd.music.wav"),
        2,
        0,
    );
    eprintln!("48 kHz stems: {check:?}");
    assert_eq!(check.lag, 0, "{check:?}");
    assert!(check.level_db.abs() < 0.1, "{check:?}");
    // The engine runs at 44.1 kHz: what the noise has above 22.05 kHz does not come back
    // (measured 38.5 dB), so this only guards against gross error.
    assert!(check.reconstruction_db > 30.0, "{check:?}");
}

/// A loud 5.1 source (every channel peaking at 0.89) is separated as stereo, downmixed the way
/// ffmpeg does it for integer output — normalised, so nothing clips: the 16-bit stems have no
/// full-scale sample and add up to that downmix.
#[test]
fn loud_surround_is_downmixed_without_clipping() {
    if !cfg!(feature = "stems") {
        return;
    }
    let Some((model, _turn)) = stems_model() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let six = tmp.path().join("six.wav");
    let made = stems_fixture(
        &[
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=0.89*sin(2*PI*220*t)|0.89*sin(2*PI*330*t)|0.89*sin(2*PI*440*t)|\
             0.89*sin(2*PI*55*t)|0.89*sin(2*PI*550*t)|0.89*sin(2*PI*660*t):\
             channel_layout=5.1:sample_rate=44100:duration=4",
            "-c:a",
            "pcm_s16le",
            six.to_str().unwrap(),
        ],
        "a loud 5.1 WAV",
    );
    if !made {
        return;
    }
    let out = sopen(
        tmp.path(),
        &["stems", six.to_str().unwrap()],
        &[("SOPEN_STEMS_MODEL", model.as_str())],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("6-channel audio is separated as stereo"),
        "{}",
        text(&out.stderr)
    );
    let downmix = tmp.path().join("downmix.wav");
    assert!(stems_fixture(
        &[
            "-i",
            six.to_str().unwrap(),
            "-ac",
            "2",
            "-rematrix_maxval",
            "1.0",
            "-c:a",
            "pcm_f32le",
            downmix.to_str().unwrap(),
        ],
        "the reference downmix",
    ));
    let (voice, music) = (
        samples(&tmp.path().join("six.voice.wav")),
        samples(&tmp.path().join("six.music.wav")),
    );
    for (name, stem) in [("voice", &voice), ("music", &music)] {
        let full = stem.iter().filter(|x| x.abs() >= 32767.0 / 32768.0).count();
        assert_eq!(full, 0, "{name}: {full} full-scale samples");
    }
    let check = check_stems(&samples(&downmix), &voice, &music, 2, 0);
    eprintln!("5.1 stems: {check:?}");
    assert_eq!(check.lag, 0, "{check:?}");
    assert!(check.level_db.abs() < 0.1, "{check:?}");
    assert!(check.reconstruction_db > 40.0, "{check:?}");
}

/// The publish barrier on the real child (spec §7a): with its stdin held open it encodes, says
/// it is ready, and publishes nothing — however long it waits — until `publish` comes; any other
/// answer, or the end of its stdin, publishes nothing at all.
#[test]
fn the_real_child_publishes_nothing_before_the_go_ahead() {
    if !cfg!(feature = "stems") {
        return;
    }
    let Some((model, _turn)) = stems_model() else {
        return;
    };
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    for answer in [Some("publish"), Some("no"), None] {
        let tmp = tempfile::tempdir().unwrap();
        let short = tmp.path().join("short.wav");
        if !tone_wav(&short, 4) {
            return;
        }
        let work = tmp.path().join("work");
        std::fs::create_dir(&work).unwrap();
        let mut child = sopen_command(tmp.path())
            .args([
                "stems",
                "--work-dir",
                work.to_str().unwrap(),
                "--wait-to-publish",
            ])
            .args(["--model", &model, "--", short.to_str().unwrap()])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let lines = stderr_lines(child.stderr.take().unwrap());
        wait_for_line(
            &lines,
            &mut child,
            &|l| l == sopen::stems::READY_LINE,
            "ready",
        );
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let voice = tmp.path().join("short.voice.wav");
        let music = tmp.path().join("short.music.wav");
        assert!(
            !voice.exists() && !music.exists(),
            "published before the go-ahead"
        );
        let mut stdin = child.stdin.take().unwrap();
        match answer {
            Some(word) => writeln!(stdin, "{word}").unwrap(),
            None => drop(stdin),
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() > deadline {
                kill_group(&mut child);
                panic!("{answer:?}: the child did not end");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let said = rest_of(&lines);
        let mut printed = String::new();
        std::io::Read::read_to_string(&mut child.stdout.take().unwrap(), &mut printed).unwrap();
        if answer == Some("publish") {
            assert!(status.success(), "{said:?}");
            assert!(voice.is_file() && music.is_file());
            assert_eq!(printed.lines().count(), 2, "{printed}");
        } else {
            assert!(!status.success(), "{answer:?}");
            assert!(!voice.exists() && !music.exists(), "{answer:?}: published");
            assert!(printed.is_empty(), "{answer:?}: {printed}");
            if answer.is_some() {
                assert!(
                    said.iter().any(|l| l.contains("nothing was published")),
                    "{said:?}"
                );
            }
        }
        assert!(!work.exists(), "{answer:?}: the work folder is left");
    }
}

/// This machine's git for a test, or `None` with a note (a failure under `SOPEN_REQUIRE_GIT=1`).
fn test_git() -> Option<()> {
    let found = Command::new("git")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success());
    if found {
        return Some(());
    }
    assert!(
        std::env::var("SOPEN_REQUIRE_GIT").map_or(true, |v| v != "1"),
        "git is required (SOPEN_REQUIRE_GIT=1) and there is none"
    );
    eprintln!("skipping: no git on this machine");
    None
}

/// 03 G-G1's fixture: two branches and a merge, an octopus merge, an annotated and a
/// lightweight tag, a remote with `main` at the local `main` and `feature` behind it, a stash,
/// two uncommitted changes. Fixed identity and dates, no config of the machine's.
const G_G1: &str = r#"set -eu
root=$1
mkdir -p "$root/home"
export HOME="$root/home" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null LC_ALL=C TZ=UTC
export GIT_AUTHOR_NAME=Ann GIT_AUTHOR_EMAIL=ann@example.com GIT_COMMITTER_NAME=Ann GIT_COMMITTER_EMAIL=ann@example.com
t=1767225600
c() { t=$((t+3600)); GIT_AUTHOR_DATE="$t +0000" GIT_COMMITTER_DATE="$t +0000" git "$@"; }
git init -q -b main "$root/repo"; cd "$root/repo"
echo one > a.txt; mkdir sub; echo s > sub/s.txt; git add -A; c commit -q -m "first commit"
git branch feature; git branch x; git branch y
echo two > b.txt; git add -A; c commit -q -m "main: second"; git tag light
git checkout -q feature; echo f > f.txt; git add -A; c commit -q -m "feature: work"
git checkout -q x; echo x > x.txt; git add -A; c commit -q -m "x: side work"
git checkout -q y; echo y > y.txt; git add -A; c commit -q -m "y: other side work"
git checkout -q main; c merge -q --no-ff -m "Merge branch 'feature'" feature
c merge -q --no-ff -m "Merge branches 'x' and 'y'" x y >/dev/null
c tag -a -m "version one" v1.0
echo three >> a.txt; git add -A; c commit -q -m "main: third"
git init -q --bare "$root/origin.git"
git remote add origin "$root/origin.git"
git push -q origin main feature
git checkout -q feature; echo more >> f.txt; git add -A; c commit -q -m "feature: ahead of origin"
git checkout -q main
git branch --set-upstream-to=origin/main main >/dev/null
echo stashed > u.txt; echo stash >> a.txt; c stash push -q -u -m "work in progress"
echo changed >> a.txt; echo new > n.txt
"#;

/// Builds G-G1's fixture under `root`: `root/repo` and its remote `root/origin.git`.
fn g_g1_fixture(root: &Path) {
    let out = Command::new("sh")
        .arg("-c")
        .arg(G_G1)
        .arg("sh")
        .arg(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// 03 G-G1 and G-D1 (`SOPEN_LIST=git`, 02 §9): in a work tree's subfolder the first page prints
/// — the frame title line is the top level, the uncommitted row first, `►main↔origin`,
/// `origin/feature`, both tags, `stash@{0}`, the octopus merge, the lanes in ASCII — then the
/// paging line; the golden text, dates in UTC.
#[test]
fn sopen_list_git_prints_the_first_page() {
    if test_git().is_none() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    g_g1_fixture(&root);
    let repo = root.join("repo");
    let home = root.join("home");
    let out = sopen(
        tmp.path(),
        &["--here", repo.join("sub").to_str().unwrap()],
        &[
            ("SOPEN_LIST", "git"),
            ("TZ", "UTC"),
            ("HOME", home.to_str().unwrap()),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let listed = text(&out.stdout);
    let lines: Vec<&str> = listed.lines().collect();
    assert_eq!(lines[0], repo.to_str().unwrap(), "{listed}");
    let golden = [
        "o         Uncommitted changes (2)  *    *",
        "| *       [feature] feature: ahead of origin  Ann  2026-01-01 10:00  a299fc4f",
        "| | =     [stash@{0}] On main: work in progress    2026-01-01 11:00  4a70fd50",
        "@/|       [►main↔origin] main: third  Ann  2026-01-01 09:00  b455002a",
        "*\\|       [v1.0] Merge branches 'x' and 'y'  Ann  2026-01-01 07:00  976b4028",
        "*\\| | |   Merge branch 'feature'  Ann  2026-01-01 06:00  cd8fa821",
        "| | | *   [y] y: other side work  Ann  2026-01-01 05:00  cf3dd192",
        "| | * |   [x] x: side work  Ann  2026-01-01 04:00  5d70bb93",
        "| * | |   [origin/feature] feature: work  Ann  2026-01-01 03:00  0b03602c",
        "* | | |   [light] main: second  Ann  2026-01-01 02:00  7ab4bb8e",
        "*/        first commit  Ann  2026-01-01 01:00  9ca3c71f",
        "9 commits · all loaded",
    ];
    assert_eq!(lines[1..], golden[..], "{listed}");
}

/// `SOPEN_STATE dialog=<id>` (02 §9, S3): an id of 03 §7 is taken — §7.8's history edits too
/// (S4: `drop`, `move-up`, `plan`) — and the run goes on, here to `SOPEN_LIST=git`'s first page
/// (whose load runs the in-progress probe too); any other word ends the run with the reason,
/// before anything is listed.
#[test]
fn sopen_state_dialog_takes_an_action_id() {
    if test_git().is_none() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    g_g1_fixture(&root);
    let repo = root.join("repo");
    let home = root.join("home");
    let run = |state: &str| {
        sopen(
            tmp.path(),
            &["--here", repo.to_str().unwrap()],
            &[
                ("SOPEN_LIST", "git"),
                ("SOPEN_STATE", state),
                ("TZ", "UTC"),
                ("HOME", home.to_str().unwrap()),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ],
        )
    };
    for state in [
        "git=pin;select=v1.0;dialog=reset",
        "git=pin;select=v1.0;dialog=drop",
        "git=pin;dialog=move-up",
        "git=pin;dialog=plan",
    ] {
        let out = run(state);
        assert!(out.status.success(), "{state}: {}", text(&out.stderr));
        assert!(
            text(&out.stdout).contains("9 commits · all loaded"),
            "{state}"
        );
    }
    let out = run("git=pin;dialog=nonsense");
    let err = text(&out.stderr);
    assert!(
        !out.status.success() && err.contains("'nonsense' is not an action id"),
        "{err}"
    );
    assert!(text(&out.stdout).is_empty(), "nothing listed");
}

/// 03 G-D1's other half: a bare repository, the inside of `.git`, a plain folder, and
/// `SOPEN_GIT=/nonexistent` → the directory listing (as `SOPEN_LIST=1`) and one line saying why.
#[test]
fn sopen_list_git_outside_a_work_tree_lists_and_says_why() {
    if test_git().is_none() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    g_g1_fixture(&root);
    let plain = root.join("plain");
    std::fs::create_dir(&plain).unwrap();
    std::fs::write(plain.join("a.txt"), "a").unwrap();
    let home = root.join("home");
    let list = |dir: &Path, git: Option<&str>| {
        let mut env = vec![
            ("SOPEN_LIST", "git"),
            ("HOME", home.to_str().unwrap()),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ];
        if let Some(git) = git {
            env.push(("SOPEN_GIT", git));
        }
        let out = sopen(tmp.path(), &["--here", dir.to_str().unwrap()], &env);
        assert!(out.status.success(), "{}", text(&out.stderr));
        text(&out.stdout)
    };
    for (dir, git, why) in [
        (root.join("origin.git"), None, "bare"),
        (root.join("repo/.git"), None, "not a work tree"),
        (plain.clone(), None, "not a repository"),
        (root.join("repo"), Some("/nonexistent"), "no git"),
    ] {
        let listed = list(&dir, git);
        let lines: Vec<&str> = listed.lines().collect();
        assert_eq!(lines[0], dir.to_str().unwrap(), "{listed}");
        assert!(
            lines[1].starts_with("..") && lines[1].ends_with("<UP>"),
            "{listed}"
        );
        let last = lines.last().unwrap();
        assert!(
            last.starts_with("git panel: ") && last.contains(why),
            "{why}: {listed}"
        );
        assert!(lines[lines.len() - 2].contains(" Listed = "), "{listed}");
    }
}

// ---------------------------------------------------------------------------------------------
// `sopen URL` (spec §4a). The browser is always a stand-in (`SOPEN_BROWSER`): a script that
// appends its arguments, one call a block ended by `---`, so no test opens a real browser. Every
// run that opens an address passes `--browser` (09 §7): the system browser's route, on every
// route, whatever the default becomes.
// `SOPEN_EDITOR_WAIT=60`: sopen waits for the stand-in's exit (a loaded machine can take longer
// than the usual 3 s to start it), so its call is recorded before sopen says "opened" — on the
// fake target too, which runs with this side's environment. `SOPEN_LISTENERS` points the
// target's port check at a table of the test's own (an empty one by default), never at what
// happens to listen on the test machine; the fake ssh adds the forward's loopback listener to
// it, as sshd opens one.

/// An address with a password, a query and a fragment: none of them may be printed.
const SECRET_URL: &str = "http://me:s3cret@127.0.0.1:1234/x?token=abc#frag9";
/// [`SECRET_URL`] as sopen prints it.
const SECRET_SHOWN: &str = "http://me:***@127.0.0.1:1234/x?…#…";

/// Nothing secret of [`SECRET_URL`] is in `text`.
fn no_secrets(text: &str) {
    for secret in ["s3cret", "token=abc", "frag9"] {
        assert!(!text.contains(secret), "{secret} printed: {text}");
    }
}

/// A stand-in browser in `dir` and the file its calls go to.
fn stand_in_browser(dir: &Path) -> (PathBuf, PathBuf) {
    let browser = dir.join("browser");
    let calls = dir.join("browser-calls");
    write_stub(
        &browser,
        format!(
            "#!/bin/sh\n{{ for a in \"$@\"; do printf '%s\\n' \"$a\"; done; echo ---; }} >> '{}'\n",
            calls.display()
        ),
    );
    (browser, calls)
}

/// The browser's calls, each its arguments.
fn browser_calls(calls: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(calls)
        .unwrap_or_default()
        .split("---\n")
        .filter(|c| !c.is_empty())
        .map(|c| c.lines().map(str::to_string).collect())
        .collect()
}

/// An empty listener table in `home` (nothing listens anywhere), for the fake ssh to add the
/// tunnel's listener to.
fn no_listeners(home: &Path) -> PathBuf {
    let table = home.join("listeners-none");
    std::fs::write(&table, "").unwrap();
    table
}

/// A listener table in `home` with the tunnel's listener on `port`, on 127.0.0.1 only.
fn loopback_listener(home: &Path, port: u16) -> PathBuf {
    let table = home.join(format!("listeners-{port}"));
    std::fs::write(
        &table,
        format!("tcp4       0      0  127.0.0.1.{port}         *.*        LISTEN       0\n"),
    )
    .unwrap();
    table
}

#[test]
fn an_address_opens_in_this_machines_browser_once_and_sopen_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let env = [
        ("SOPEN_BROWSER", browser.to_str().unwrap()),
        ("SOPEN_EDITOR_WAIT", "60"),
        ("SOPEN_LOG", "debug"),
        ("PATH", ssh.path.as_str()),
    ];
    let out = sopen(tmp.path(), &["--browser", SECRET_URL], &env);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        format!("opened {SECRET_SHOWN} in the browser\n")
    );
    // The browser, and only the browser, gets it whole; nothing printed (debug included) does.
    assert_eq!(browser_calls(&calls), [[SECRET_URL]]);
    no_secrets(&text(&out.stdout));
    no_secrets(&text(&out.stderr));
    assert!(
        text(&out.stderr).contains(SECRET_SHOWN),
        "{}",
        text(&out.stderr)
    );
    // `--here`, and a target that is this machine: here too, never over ssh.
    for (args, extra) in [
        (vec!["--here", "--browser", SECRET_URL], None),
        (vec!["--target", "localhost", "--browser", SECRET_URL], None),
        (
            vec!["--browser", SECRET_URL],
            Some(("SOPEN_TARGET", "127.0.0.1")),
        ),
    ] {
        let mut env = env.to_vec();
        env.extend(extra);
        let out = sopen(tmp.path(), &args, &env);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
    assert_eq!(browser_calls(&calls).len(), 4);
    assert!(ssh.argv().is_none(), "ssh ran");
    // A browser that fails is said, as an error, without the secrets.
    write_stub(&browser, "#!/bin/sh\nexit 4\n");
    let out = sopen(tmp.path(), &["--browser", SECRET_URL], &env);
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert!(
        err.contains(&format!(
            "sopen: cannot open {SECRET_SHOWN} in the browser: "
        )),
        "{err}"
    );
    no_secrets(&err);
}

#[test]
fn an_address_with_app_or_hex_is_a_usage_error_and_a_malformed_one_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let env = [
        ("SOPEN_BROWSER", browser.to_str().unwrap()),
        ("SOPEN_EDITOR_WAIT", "60"),
    ];
    let url = "http://127.0.0.1:1234/";
    for (args, code, says) in [
        (
            vec!["--browser", "--app", "Safari", SECRET_URL],
            2,
            "sopen: --app opens a file; ",
        ),
        (
            vec!["--browser", "--hex", SECRET_URL],
            2,
            "sopen: --hex opens a file; ",
        ),
        (
            vec!["--browser", "http://"],
            1,
            "sopen: not an address sopen can open: no host in 'http://'",
        ),
        (
            vec!["--browser", "http://me:s3cret@box:99999/?token=abc#frag9"],
            1,
            "sopen: not an address sopen can open: '99999' is not a port",
        ),
        // A loopback address by another spelling is refused, not tunnelled or passed on.
        (
            vec![
                "--target",
                HOST,
                "--browser",
                "http://127.1:1234/?token=abc",
            ],
            1,
            "is read by browsers as an IPv4 address (write the host plainly (127.0.0.1))",
        ),
        // The hidden flag is HOST's, for an address, with --here.
        (vec!["--hold-until-eof", url], 2, "--here"),
        (
            vec!["--here", "--hold-until-eof", "box:/x"],
            2,
            "sopen: --hold-until-eof is for an http(s):// address",
        ),
    ] {
        let out = sopen(tmp.path(), &args, &env);
        let err = text(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{args:?}: {err}");
        assert!(err.contains(says), "{args:?}: {err}");
        no_secrets(&err);
    }
    assert!(browser_calls(&calls).is_empty(), "the browser was called");
}

/// `--browser` is for an address (09 §7): with a file SOURCE — a remote one, a local one, one
/// that would go to a target — it is a usage error, as `--hold-until-eof` is, said on one line
/// before anything is read or run.
#[test]
fn browser_with_a_file_is_a_usage_error() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let local = tmp.path().join("a.png");
    small_png(&local);
    let env = [
        ("SOPEN_BROWSER", browser.to_str().unwrap()),
        ("SOPEN_EDITOR_WAIT", "60"),
        ("PATH", ssh.path.as_str()),
    ];
    for args in [
        vec!["--browser", "box:/x"],
        vec!["--browser", local.to_str().unwrap()],
        vec!["--here", "--browser", local.to_str().unwrap()],
        vec!["--target", HOST, "--browser", "box:/x.png"],
        vec!["--browser", "--app", "ImHex", local.to_str().unwrap()],
    ] {
        let out = sopen(tmp.path(), &args, &env);
        let err = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        assert_eq!(
            err, "sopen: --browser is for an http(s):// address, not a file\n",
            "{args:?}"
        );
        assert_eq!(text(&out.stdout), "", "{args:?}");
    }
    assert!(ssh.argv().is_none(), "ssh ran");
    assert!(browser_calls(&calls).is_empty(), "the browser was called");
}

/// `sopen --here --hold-until-eof URL` with `table` as the listener table: the running child,
/// its stdout and stderr (at their end).
fn held(
    home: &Path,
    browser: &Path,
    url: &str,
    table: &Path,
) -> (
    Reaped,
    std::sync::mpsc::Receiver<Vec<u8>>,
    std::sync::mpsc::Receiver<Vec<u8>>,
) {
    let mut cmd = held_command(home, browser, url, table);
    cmd.stdout(std::process::Stdio::piped());
    let mut guard = Reaped(Some(cmd.spawn().unwrap()));
    let child = guard.0.as_mut().unwrap();
    let stdout = collected(child.stdout.take());
    let stderr = collected(child.stderr.take());
    (guard, stdout, stderr)
}

/// HOST's half as the other side starts it (`--here --hold-until-eof --browser -- URL`), its
/// input and stderr piped; the caller sets its stdout.
fn held_command(home: &Path, browser: &Path, url: &str, table: &Path) -> Command {
    let mut cmd = sopen_command(home);
    cmd.args(["--here", "--hold-until-eof", "--browser", "--", url])
        .env("SOPEN_BROWSER", browser)
        .env("SOPEN_EDITOR_WAIT", "60")
        .env("SOPEN_LISTENERS", table)
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    cmd
}

/// The other side of a tunnel: `--here --hold-until-eof URL` opens the browser, says the fixed
/// cue (nothing of the address), and then stays until its input ends — the other machine's
/// sopen ending — and exits 0.
#[test]
fn hold_until_eof_opens_then_waits_for_the_inputs_end() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let url = "http://127.0.0.1:50000/x?token=abc";
    let table = loopback_listener(tmp.path(), 50000);
    let (mut guard, stdout, stderr) = held(tmp.path(), &browser, url, &table);
    let deadline = std::time::Instant::now() + HANG_GUARD;
    while browser_calls(&calls).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the browser was not called"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(browser_calls(&calls), [[url]]);
    // Opened, input still open: it holds.
    // A while, not a deadline (F-timing): nothing but time shows a run holding, and a run
    // that holds never fails here — a longer while would only slow the test.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let child = guard.0.as_mut().unwrap();
    assert!(child.try_wait().unwrap().is_none(), "it did not hold");
    drop(child.stdin.take());
    let status = loop {
        if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "it did not end at its input's end"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    guard.0 = None;
    let err = stderr.recv_timeout(HANG_GUARD).expect("its stderr ended");
    assert_eq!(status.code(), Some(0), "{}", text(&err));
    assert_eq!(
        text(&stdout.recv_timeout(HANG_GUARD).expect("its stdout ended")),
        format!("{}\n", sopen::url::TUNNEL_OPEN)
    );
}

/// HOST's half with its output gone before it says the cue (the other side's reader closed
/// early): the cue's write fails and is ignored — no panic — and it still holds until its input
/// ends, then exits 0 (09 §7: cues are never `println!`).
#[test]
fn hold_until_eof_with_its_output_closed_still_holds_and_exits_0() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let url = "http://127.0.0.1:50000/";
    let table = loopback_listener(tmp.path(), 50000);
    // A pipe whose reader is gone before sopen starts: every write to it fails (EPIPE).
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut cmd = held_command(tmp.path(), &browser, url, &table);
    cmd.stdout(writer);
    let mut guard = Reaped(Some(cmd.spawn().unwrap()));
    drop(cmd);
    let stderr = collected(guard.0.as_mut().unwrap().stderr.take());
    let deadline = std::time::Instant::now() + HANG_GUARD;
    while browser_calls(&calls).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the browser was not called"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Past the cue's write: it holds still.
    // A while, not a deadline (F-timing): nothing but time shows a run holding, and a run
    // that holds never fails here — a longer while would only slow the test.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let child = guard.0.as_mut().unwrap();
    let early = child.try_wait().unwrap();
    drop(child.stdin.take());
    let status = loop {
        if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "it did not end at its input's end"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    guard.0 = None;
    let err = text(&stderr.recv_timeout(HANG_GUARD).expect("its stderr ended"));
    assert!(
        early.is_none(),
        "it ended before its input did ({early:?}): {err}"
    );
    assert_eq!(status.code(), Some(0), "{err}");
    assert!(!err.contains("panicked"), "{err}");
    assert_eq!(browser_calls(&calls), [[url]]);
}

/// The tunnel's port open to the network on HOST (sshd's `GatewayPorts yes` binds a forward to
/// every interface): HOST's half refuses before the browser opens. So it does without positive
/// evidence — no listener seen on the port, a table it cannot read: the check fails closed.
#[test]
fn hold_until_eof_refuses_a_port_open_to_the_network() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let url = "http://127.0.0.1:50000/";
    let wildcard = tmp.path().join("listeners-wildcard");
    // netstat's `*.50000` (macOS) and /proc's 0.0.0.0:C350 (Linux) beside a loopback one.
    std::fs::write(
        &wildcard,
        "tcp4       0      0  127.0.0.1.50000        *.*                    LISTEN       0\n\
         tcp4       0      0  *.50000                *.*                    LISTEN       0\n\
            0: 00000000:C350 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000 0 1 1\n",
    )
    .unwrap();
    let missing = tmp.path().join("no-such-table");
    let elsewhere = loopback_listener(tmp.path(), 50001);
    let unseen = "cannot confirm the tunnel is private on ";
    for (table, says) in [
        (&wildcard, "the tunnel's port 50000 listens on 0.0.0.0 on "),
        (&missing, "cannot read SOPEN_LISTENERS"),
        (&no_listeners(tmp.path()), unseen),
        (&elsewhere, unseen),
    ] {
        let (mut guard, stdout, stderr) = held(tmp.path(), &browser, url, table);
        // Its end, at most the hang guard: one that did not refuse would hold until its input
        // ends, which this side holds (F-timing).
        let (status, err) = end_of(&mut guard, &stderr);
        assert_eq!(status.code(), Some(1), "{err}");
        assert!(err.contains(says), "{err}");
        if says == unseen {
            assert!(err.contains("(no listener seen on port 50000)"), "{err}");
        }
        let said = stdout.recv_timeout(HANG_GUARD).expect("its stdout ended");
        assert_eq!(text(&said), "", "the cue was said");
    }
    assert!(browser_calls(&calls).is_empty(), "the browser was called");
}

/// `sopen --target HOST <args>` through the fake ssh, HOST's half the real binary (unless `env`
/// names another `SOPEN_TARGET_BIN`), its input none and its stderr piped; the caller sets its
/// stdout.
fn tunnelled_command(
    home: &Path,
    ssh: &FakeSsh,
    browser: &Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> Command {
    let mut cmd = sopen_command(home);
    cmd.args(["--target", HOST])
        .args(args)
        .env("PATH", &ssh.path)
        .env("SOPEN_TARGET_BIN", env!("CARGO_BIN_EXE_sopen"))
        .env("SOPEN_BROWSER", browser)
        .env("SOPEN_EDITOR_WAIT", "60")
        .env("SOPEN_LISTENERS", no_listeners(home))
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd
}

/// A run of `sopen --target HOST --browser URL` through the fake ssh, HOST's half the real
/// binary (unless `env` names another `SOPEN_TARGET_BIN`): its stdout lines as they come, its
/// stderr at its end.
struct Tunnelled {
    guard: Reaped,
    lines: std::sync::mpsc::Receiver<String>,
    stderr: std::sync::mpsc::Receiver<Vec<u8>>,
}

impl Tunnelled {
    fn start(home: &Path, ssh: &FakeSsh, browser: &Path, url: &str, env: &[(&str, &str)]) -> Self {
        let cmd = tunnelled_command(home, ssh, browser, &["--browser", url], env);
        Self::spawn(cmd)
    }

    /// [`Tunnelled::start`] with `args` after `--target HOST` (no `--browser` unless given).
    fn start_with(
        home: &Path,
        ssh: &FakeSsh,
        browser: &Path,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Self {
        Self::spawn(tunnelled_command(home, ssh, browser, args, env))
    }

    fn spawn(mut cmd: Command) -> Self {
        cmd.stdout(std::process::Stdio::piped());
        let mut guard = Reaped(Some(cmd.spawn().unwrap()));
        let child = guard.0.as_mut().unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let stderr = collected(child.stderr.take());
        Self {
            guard,
            lines,
            stderr,
        }
    }

    /// The first stdout line, within [`HANG_GUARD`].
    fn first_line(&self) -> String {
        self.lines.recv_timeout(HANG_GUARD).unwrap_or_else(|_| {
            let err = self
                .stderr
                .recv_timeout(std::time::Duration::from_millis(100))
                .unwrap_or_default();
            panic!(
                "no line from sopen within {HANG_GUARD:?}; stderr: {}",
                text(&err)
            )
        })
    }

    /// Once sopen has ended: the stdout lines not taken yet, to the output's end, at most
    /// [`HANG_GUARD`] — a ceiling for a hang only. Not until a quiet while (5 s once): a line the
    /// reader is slow to pass on would be missed, and a check that none is left would pass on
    /// nothing read (F-timing). Only sopen holds the pipe: what it starts gets pipes of its own or
    /// none, and a child another test forks holds a copy only until its exec (close-on-exec).
    fn to_end(&self) -> Vec<String> {
        let deadline = std::time::Instant::now() + HANG_GUARD;
        let mut lines = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => lines.push(line),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return lines,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    panic!("sopen's stdout did not end within {HANG_GUARD:?}: {lines:?}")
                }
            }
        }
    }

    fn signal(&self, signal: i32) {
        let pid = self.guard.0.as_ref().unwrap().id() as i32;
        // SAFETY: the child is ours and not reaped yet, so the id is still its own.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
    }

    /// Its exit status and stderr ([`end_of`]).
    fn ended(&mut self) -> (std::process::ExitStatus, String) {
        end_of(&mut self.guard, &self.stderr)
    }
}

/// The exit status of `guard`'s sopen once it has exited — the guard then has nothing left to
/// kill — and `stderr` to its end; each waited for at most [`HANG_GUARD`], a ceiling for a hang
/// only (F-timing). Where the test stops sopen (a signal), nothing else ends the run within it:
/// HOST's half — the real one, or the stand-in with `FAKE_SOPEN_HOLD` — reads its input to its
/// end, which only sopen's stop or its own end brings, and the lingering ssh stays until the test
/// ends ([`FakeSsh`]). A
/// stderr whose end does not come within it fails the test: taken as empty, it would let a check
/// that a line is not there (`no_secrets`, no `panicked`) pass on nothing read.
fn end_of(
    guard: &mut Reaped,
    stderr: &std::sync::mpsc::Receiver<Vec<u8>>,
) -> (std::process::ExitStatus, String) {
    let deadline = std::time::Instant::now() + HANG_GUARD;
    let status = loop {
        if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "sopen did not end within {HANG_GUARD:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    guard.0 = None;
    let err = stderr.recv_timeout(HANG_GUARD).unwrap_or_else(|_| {
        panic!("sopen ended {status}, but its stderr did not end within {HANG_GUARD:?}")
    });
    (status, text(&err))
}

/// A pid that is gone: reaped, not even a zombie.
fn reaped(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process (a zombie included) exists.
    unsafe { libc::kill(pid, 0) != 0 }
}

/// The children of `pid` now.
fn children(pid: i32) -> Vec<i32> {
    let out = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid="])
        .output()
        .unwrap();
    text(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace().map(|n| n.parse::<i32>());
            match (f.next(), f.next()) {
                (Some(Ok(child)), Some(Ok(parent))) if parent == pid => Some(child),
                _ => None,
            }
        })
        .collect()
}

/// The fake ssh's pids and its parents' (the tunnel's guard), and the guards' children (ssh
/// and the watcher) as they are now.
fn tunnel_pids(ssh: &FakeSsh) -> Vec<i32> {
    let mut pids: Vec<i32> = ssh
        .lines("ssh-pids")
        .unwrap_or_default()
        .iter()
        .flat_map(|l| l.split_whitespace().map(|p| p.parse::<i32>().unwrap()))
        .collect();
    let guards: Vec<i32> = pids.iter().skip(1).step_by(2).copied().collect();
    for guard in guards {
        pids.extend(children(guard));
    }
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// Every one of `pids` is reaped within [`HANG_GUARD`]: no ssh, guard or watcher is left running
/// or a zombie. The guard is a ceiling only: the lingering ssh, the one stand-in that would not
/// end with its input, stays until the test ends ([`FakeSsh`]). Nothing is signalled here: a pid
/// seen gone may already be another process's, and what outlived sopen ends with the test.
fn all_gone(pids: &[i32]) {
    assert!(!pids.is_empty());
    let deadline = std::time::Instant::now() + HANG_GUARD;
    for &pid in pids {
        while !reaped(pid) {
            assert!(
                std::time::Instant::now() < deadline,
                "{pid} of the tunnel outlived sopen (running, or a zombie)"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// The calls the fake ssh recorded, each its arguments.
fn ssh_calls(ssh: &FakeSsh) -> Vec<Vec<String>> {
    std::fs::read_to_string(ssh.dir.join("calls"))
        .unwrap_or_default()
        .split("---\n")
        .filter(|c| !c.is_empty())
        .map(|c| c.lines().map(str::to_string).collect())
        .collect()
}

#[test]
fn a_loopback_address_on_a_target_goes_through_a_tunnel_that_ends_with_sopen() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let mut run = Tunnelled::start(
        tmp.path(),
        &ssh,
        &browser,
        SECRET_URL,
        &[("SOPEN_LOG", "debug")],
    );
    assert_eq!(
        run.first_line(),
        format!("{SECRET_SHOWN} is open on {HOST} through a tunnel — Ctrl-C closes it")
    );
    let pids = tunnel_pids(&ssh);
    // HOST's browser got the address as written.
    assert_eq!(browser_calls(&calls), [[SECRET_URL]]);
    let made = ssh_calls(&ssh);
    assert_eq!(made.len(), 1, "{made:#?}");
    let argv = &made[0];
    // Its own connection, never sopen's master; ExitOnForwardFailure; no terminal, and this
    // side's input (no -n); the address's own port on HOST, bound to its loopback.
    let at = argv.iter().position(|a| a == HOST).unwrap();
    let before: Vec<&str> = argv[..at].iter().map(String::as_str).collect();
    for (i, pair) in [
        ["-S", "none"],
        ["-o", "ControlMaster=no"],
        ["-o", "ExitOnForwardFailure=yes"],
        ["-o", "ServerAliveInterval=10"],
        ["-o", "ConnectTimeout=15"],
        ["-R", "127.0.0.1:1234:127.0.0.1:1234"],
    ]
    .iter()
    .enumerate()
    {
        assert!(before.windows(2).any(|w| w == pair), "{i}: {before:?}");
    }
    assert!(
        before.contains(&"-T") && !before.contains(&"-n"),
        "{before:?}"
    );
    assert!(
        !before.iter().any(|a| a.contains("ControlPersist")),
        "{before:?}"
    );
    assert_eq!(argv.last().unwrap(), &q(SECRET_URL));
    assert!(argv.contains(&q("--hold-until-eof")), "{argv:#?}");
    // `--browser` goes to HOST's half with it, before the address (09 §7).
    assert_eq!(
        argv[argv.len() - 4..],
        [
            q("--hold-until-eof"),
            q("--browser"),
            q("--"),
            q(SECRET_URL)
        ],
        "{argv:#?}"
    );

    // SIGTERM (as Ctrl-C) closes it: exit 0, and ssh, the guard and its watcher are gone.
    run.signal(libc::SIGTERM);
    let (status, err) = run.ended();
    assert_eq!(status.code(), Some(0), "{err}");
    // Nothing printed — HOST's debug lines and this side's included — holds the secrets.
    assert!(err.contains("sopen[debug]"), "{err}");
    no_secrets(&err);
    no_secrets(&run.to_end().join("\n"));
    assert!(pids.len() >= 3, "{pids:?}");
    all_gone(&pids);
}

#[test]
fn a_taken_port_on_the_target_takes_another() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let url = "http://localhost:1234/x";
    let mut run = Tunnelled::start(
        tmp.path(),
        &ssh,
        &browser,
        url,
        &[("FAKE_SSH_TAKEN", "1234")],
    );
    let line = run.first_line();
    let pids = tunnel_pids(&ssh);
    let made = ssh_calls(&ssh);
    assert_eq!(made.len(), 2, "{made:#?}");
    let forward = |call: &[String]| {
        let at = call.iter().position(|a| a == "-R").unwrap();
        call[at + 1].clone()
    };
    assert_eq!(forward(&made[0]), "127.0.0.1:1234:localhost:1234");
    let port: u16 = forward(&made[1])
        .strip_prefix("127.0.0.1:")
        .and_then(|f| f.strip_suffix(":localhost:1234"))
        .unwrap()
        .parse()
        .unwrap();
    assert!((49152..=65535).contains(&port), "{port}");
    let there = format!("http://localhost:{port}/x");
    assert_eq!(browser_calls(&calls), [[there.clone()]]);
    assert_eq!(
        line,
        format!(
            "{url} is open on {HOST} as {there} through a tunnel (port 1234 could not be \
             forwarded there) — Ctrl-C closes it"
        )
    );
    run.signal(libc::SIGINT);
    let (status, err) = run.ended();
    assert_eq!(status.code(), Some(0), "{err}");
    // ssh's own failure line is read, not passed on; sopen says what it does instead.
    assert!(!err.contains("remote port forwarding failed"), "{err}");
    assert!(
        err.contains(&format!(
            "sopen: port 1234 could not be forwarded on {HOST} (taken there, or forwarding \
             refused) — trying {port}"
        )),
        "{err}"
    );
    all_gone(&pids);
}

/// sopen killed outright (SIGKILL: nothing of it runs) still ends the tunnel — even when ssh
/// would stay for the forwarded connections a browser keeps open (`FAKE_SSH_LINGER`).
#[test]
fn a_killed_sopen_leaves_no_tunnel() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, _) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let url = "http://127.0.0.1:1234/";
    let mut run = Tunnelled::start(tmp.path(), &ssh, &browser, url, &[("FAKE_SSH_LINGER", "1")]);
    assert!(run.first_line().contains("through a tunnel"));
    let pids = tunnel_pids(&ssh);
    run.signal(libc::SIGKILL);
    let (status, _) = run.ended();
    assert_eq!(status.code(), None);
    all_gone(&pids);
}

/// HOST's sopen ends by itself (killed there, say) while ssh stays for the browser's
/// connections (`FAKE_SSH_LINGER`, its output closed as OpenSSH's is once the session ends):
/// this side sees the session's end, closes the tunnel and exits 1 — HOST gave no exit code. The
/// lingering ssh stays until the test ends ([`FakeSsh`]), so an end within [`end_of`]'s hang
/// guard, with that line, is this side's doing: no clock decides it (F-timing).
#[test]
fn hosts_sopen_ending_closes_the_tunnel() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, _) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let url = "http://127.0.0.1:1234/";
    let mut run = Tunnelled::start(
        tmp.path(),
        &ssh,
        &browser,
        url,
        &[
            ("FAKE_SSH_LINGER", "1"),
            ("SOPEN_TARGET_BIN", ssh.sopen.to_str().unwrap()),
            ("FAKE_SOPEN_SAY", sopen::url::TUNNEL_OPEN),
        ],
    );
    assert!(run.first_line().contains("through a tunnel"));
    let pids = tunnel_pids(&ssh);
    let (status, err) = run.ended();
    assert_eq!(status.code(), Some(1), "{err}");
    assert!(
        err.contains(&format!(
            "sopen: sopen on {HOST} ended while ssh stayed for the browser's connections; the \
             tunnel to {url} is closed"
        )),
        "{err}"
    );
    all_gone(&pids);
}

/// The tunnel's port open to the network on HOST: HOST's sopen refuses before its browser
/// opens, and this side ends with it, leaving nothing.
#[test]
fn a_tunnel_open_to_the_network_on_the_target_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let table = tmp.path().join("listeners-wildcard");
    std::fs::write(
        &table,
        "tcp46      0      0  *.1234                 *.*                    LISTEN       0\n",
    )
    .unwrap();
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "--browser", "http://127.0.0.1:1234/"],
        &[
            ("PATH", ssh.path.as_str()),
            ("SOPEN_TARGET_BIN", env!("CARGO_BIN_EXE_sopen")),
            ("SOPEN_BROWSER", browser.to_str().unwrap()),
            ("SOPEN_EDITOR_WAIT", "60"),
            ("SOPEN_LISTENERS", table.to_str().unwrap()),
        ],
    );
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains("the tunnel's port 1234 listens on 0.0.0.0 on "),
        "{err}"
    );
    assert!(err.contains("refused, nothing was opened"), "{err}");
    assert_eq!(text(&out.stdout), "");
    assert!(browser_calls(&calls).is_empty(), "the browser was called");
    all_gone(&tunnel_pids(&ssh));

    // No listener seen on HOST for the tunnel's port: refused too — no positive evidence.
    let none = no_listeners(tmp.path());
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "--browser", "http://127.0.0.1:1234/"],
        &[
            ("PATH", ssh.path.as_str()),
            ("SOPEN_TARGET_BIN", env!("CARGO_BIN_EXE_sopen")),
            ("SOPEN_BROWSER", browser.to_str().unwrap()),
            ("SOPEN_EDITOR_WAIT", "60"),
            ("SOPEN_LISTENERS", none.to_str().unwrap()),
            ("FAKE_SSH_NO_BIND", "1"),
        ],
    );
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains("cannot confirm the tunnel is private on "),
        "{err}"
    );
    assert!(err.contains("(no listener seen on port 1234)"), "{err}");
    assert_eq!(text(&out.stdout), "");
    assert!(browser_calls(&calls).is_empty(), "the browser was called");
    all_gone(&tunnel_pids(&ssh));
}

/// A non-loopback address goes to HOST's sopen as it is: no tunnel, no hold.
#[test]
fn another_address_on_a_target_is_opened_there_as_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let url = "https://example.com/a?b";
    let out = sopen(
        tmp.path(),
        &["--target", HOST, "--browser", url],
        &[
            ("PATH", ssh.path.as_str()),
            ("SOPEN_TARGET_BIN", env!("CARGO_BIN_EXE_sopen")),
            ("SOPEN_BROWSER", browser.to_str().unwrap()),
            ("SOPEN_EDITOR_WAIT", "60"),
            ("SOPEN_LOG", "debug"),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(browser_calls(&calls), [[url]]);
    assert_eq!(
        text(&out.stdout),
        "opened https://example.com/a?… in the browser\n"
    );
    assert!(!text(&out.stderr).contains("?b"), "{}", text(&out.stderr));
    let argv = ssh.argv().unwrap();
    assert!(!argv
        .iter()
        .any(|a| a == "-R" || a.contains("hold-until-eof")));
    assert!(argv.contains(&"-n".to_string()), "{argv:#?}");
    assert_eq!(argv.last().unwrap(), &q(url));
    // `--browser` goes to HOST's sopen with it, before the address (09 §7).
    assert_eq!(
        argv[argv.len() - 4..],
        [q("sopen"), q("--browser"), q("--"), q(url)],
        "{argv:#?}"
    );
}

/// `SOPEN_WEB` (09 §4) travels with `--target` as the other hooks do, on the file route and on
/// an address's, so the fallback is HOST's own: it reaches HOST's command line before the
/// script that runs sopen there, and is absent when it is not set here.
#[test]
fn sopen_web_travels_to_host() {
    let tmp = tempfile::tempdir().unwrap();
    let ssh = FakeSsh::new(tmp.path());
    let bin = ssh.sopen.to_str().unwrap();
    let page = format!("{HOST}:/tmp/a.html");
    for (args, web) in [
        (vec!["--target", HOST, page.as_str()], true),
        (
            vec!["--target", HOST, "--browser", "https://example.com/"],
            true,
        ),
        (vec!["--target", HOST, page.as_str()], false),
    ] {
        let mut env = vec![("PATH", ssh.path.as_str()), ("SOPEN_TARGET_BIN", bin)];
        if web {
            env.push(("SOPEN_WEB", "off"));
        }
        let out = sopen(tmp.path(), &args, &env);
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        let argv = ssh.argv().expect("ssh ran");
        let at = argv.iter().position(|a| *a == q("env")).expect("env words");
        let sh = argv.iter().position(|a| *a == q("sh")).expect("the script");
        let words = &argv[at + 1..sh];
        assert_eq!(
            words.contains(&q("SOPEN_WEB=off")),
            web,
            "{args:?}: {argv:#?}"
        );
    }
}

/// Without `--browser` an address opens in xtools (09 §7); a process with no web engine
/// (`SOPEN_WEB=off`, as Linux without WebKitGTK) takes §4's fallback on every route, before any
/// window: one stderr line, then the system browser and today's lines — here; through a tunnel,
/// HOST's half saying no window cue, so this side says today's open line; and passed to HOST as
/// written. A `DISPLAY` name, so Linux takes the fallback and not the no-display route — which,
/// without one, is the system browser as today with no line (§4, §8).
#[test]
fn without_a_web_engine_an_address_opens_in_the_system_browser_after_a_line() {
    let off = ("SOPEN_WEB", "off");
    let line = |shown: &str| {
        format!(
            "sopen: no web engine here (turned off (SOPEN_WEB=off)); opening {shown} in the \
             system browser"
        )
    };
    // Here.
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let env = [
        ("SOPEN_BROWSER", browser.to_str().unwrap()),
        ("SOPEN_EDITOR_WAIT", "60"),
        ("DISPLAY", ":77"),
        off,
    ];
    let out = sopen(tmp.path(), &["--here", SECRET_URL], &env);
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert_eq!(err, format!("{}\n", line(SECRET_SHOWN)));
    assert_eq!(
        text(&out.stdout),
        format!("opened {SECRET_SHOWN} in the browser\n")
    );
    assert_eq!(browser_calls(&calls), [[SECRET_URL]]);
    no_secrets(&text(&out.stdout));
    #[cfg(target_os = "linux")]
    {
        let mut cmd = sopen_command(tmp.path());
        cmd.args(["--here", SECRET_URL])
            .env("SOPEN_BROWSER", &browser)
            .env("SOPEN_EDITOR_WAIT", "60")
            .env("SOPEN_WEB", "off")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY");
        let out = finished(cmd, "sopen URL without a display");
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert_eq!(text(&out.stderr), "", "no display: today's route, no line");
        assert_eq!(browser_calls(&calls).len(), 2);
    }

    // Through a tunnel: HOST's half (the real one) gets no `--browser`, falls back, says only
    // the open cue.
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let mut run = Tunnelled::start_with(tmp.path(), &ssh, &browser, &[SECRET_URL], &[off]);
    assert_eq!(
        run.first_line(),
        format!("{SECRET_SHOWN} is open on {HOST} through a tunnel — Ctrl-C closes it")
    );
    let pids = tunnel_pids(&ssh);
    assert_eq!(browser_calls(&calls), [[SECRET_URL]]);
    let argv = &ssh_calls(&ssh)[0];
    assert_eq!(
        argv[argv.len() - 3..],
        [q("--hold-until-eof"), q("--"), q(SECRET_URL)],
        "{argv:#?}"
    );
    run.signal(libc::SIGTERM);
    let (status, err) = run.ended();
    assert_eq!(status.code(), Some(0), "{err}");
    assert!(err.contains(&line(SECRET_SHOWN)), "{err}");
    assert_eq!(run.to_end(), Vec::<String>::new());
    no_secrets(&err);
    all_gone(&pids);

    // Passed to HOST as written.
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let url = "https://example.com/a?b";
    let out = sopen(
        tmp.path(),
        &["--target", HOST, url],
        &[
            ("PATH", ssh.path.as_str()),
            ("SOPEN_TARGET_BIN", env!("CARGO_BIN_EXE_sopen")),
            ("SOPEN_BROWSER", browser.to_str().unwrap()),
            ("SOPEN_EDITOR_WAIT", "60"),
            off,
        ],
    );
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(err.contains(&line("https://example.com/a?…")), "{err}");
    assert_eq!(
        text(&out.stdout),
        "opened https://example.com/a?… in the browser\n"
    );
    assert_eq!(browser_calls(&calls), [[url]]);
    let argv = ssh.argv().unwrap();
    assert_eq!(
        argv[argv.len() - 3..],
        [q("sopen"), q("--"), q(url)],
        "{argv:#?}"
    );
}

/// An output nobody reads (`| head -0`, a session gone) does not end the system browser's route
/// in a panic: `--browser` and §4's fallback open the address and exit 0, their lines written
/// ignoring the error. The output's reader is closed before sopen starts, so its first write
/// fails.
#[test]
fn an_address_with_its_output_closed_ends_0_without_a_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    for (args, web) in [
        (vec!["--here", "--browser", SECRET_URL], None),
        (vec!["--here", SECRET_URL], Some(("SOPEN_WEB", "off"))),
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut cmd = sopen_command(tmp.path());
        cmd.args(&args)
            .env("SOPEN_BROWSER", &browser)
            .env("SOPEN_EDITOR_WAIT", "60")
            .env("DISPLAY", ":77")
            .stdin(std::process::Stdio::null())
            .stdout(writer)
            .stderr(std::process::Stdio::piped());
        if let Some((k, v)) = web {
            cmd.env(k, v);
        }
        let mut guard = Reaped(Some(cmd.spawn().unwrap()));
        let stderr = collected(guard.0.as_mut().unwrap().stderr.take());
        drop(cmd);
        let deadline = std::time::Instant::now() + RUN_LIMIT;
        let status = loop {
            if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
                break status;
            }
            assert!(std::time::Instant::now() < deadline, "{args:?}: no end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        guard.0 = None;
        let err = text(&stderr.recv_timeout(RUN_LIMIT).unwrap());
        assert_eq!(status.code(), Some(0), "{args:?}: {err}");
        assert!(!err.contains("panicked"), "{args:?}: {err}");
    }
    assert_eq!(browser_calls(&calls), [[SECRET_URL], [SECRET_URL]]);
}

// ---------------------------------------------------------------------------------------------
// The cues of 09 §7 on this side. HOST's half is the stand-in sopen playing a HOST of any
// version (`FAKE_SOPEN_SAY`, `FAKE_SOPEN_HOLD`): an older one, or one that opened the system
// browser, says only `sopen-tunnel-open`; one that opened the address's window says
// `sopen-tunnel-window` before it, and `sopen-tunnel-closed` once the window is closed.

/// A tunnelled run of `url` whose HOST half says `say`, one line each, then exits — or, with
/// `FAKE_SOPEN_HOLD` in `env`, reads its input to the end first.
fn host_saying(
    home: &Path,
    ssh: &FakeSsh,
    browser: &Path,
    url: &str,
    say: &[&str],
    env: &[(&str, &str)],
) -> Tunnelled {
    let say = say.join("\n");
    let mut env = env.to_vec();
    env.extend([
        ("SOPEN_TARGET_BIN", ssh.sopen.to_str().unwrap()),
        ("FAKE_SOPEN_SAY", say.as_str()),
    ]);
    Tunnelled::start(home, ssh, browser, url, &env)
}

/// The open line once HOST's window cue came first (09 §7).
fn window_line(shown: &str) -> String {
    format!(
        "{shown} is open on {HOST} through a tunnel — closing its window there, or Ctrl-C here, \
         closes it"
    )
}

/// The line once HOST's window was closed (09 §7).
fn closed_line(shown: &str) -> String {
    format!("{shown}: its window on {HOST} was closed; the tunnel is closed")
}

/// The open line says that closing HOST's window closes the tunnel only after HOST's window
/// cue — on the address's own port and on a fallback one; a HOST without it (older, or on the
/// system browser) gets today's line. The cues are never shown.
#[test]
fn the_open_line_names_hosts_window_only_after_its_cue() {
    use sopen::url::{TUNNEL_OPEN, TUNNEL_WINDOW};
    let hold = ("FAKE_SOPEN_HOLD", "1");
    for (say, want) in [
        (
            vec![TUNNEL_OPEN],
            format!("{SECRET_SHOWN} is open on {HOST} through a tunnel — Ctrl-C closes it"),
        ),
        (vec![TUNNEL_WINDOW, TUNNEL_OPEN], window_line(SECRET_SHOWN)),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let (browser, _) = stand_in_browser(tmp.path());
        let ssh = FakeSsh::new(tmp.path());
        let mut run = host_saying(tmp.path(), &ssh, &browser, SECRET_URL, &say, &[hold]);
        assert_eq!(run.first_line(), want, "{say:?}");
        let pids = tunnel_pids(&ssh);
        // HOST's half got `--browser`, as the real one does.
        let argv = ssh.sopen_argv().unwrap();
        assert_eq!(
            argv,
            ["--here", "--hold-until-eof", "--browser", "--", SECRET_URL],
            "{say:?}"
        );
        run.signal(libc::SIGTERM);
        let (status, err) = run.ended();
        assert_eq!(status.code(), Some(0), "{say:?}: {err}");
        assert_eq!(run.to_end(), Vec::<String>::new(), "{say:?}");
        no_secrets(&err);
        all_gone(&pids);
    }

    // A fallback port: the same window form.
    let tmp = tempfile::tempdir().unwrap();
    let (browser, _) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let url = "http://localhost:1234/x";
    let mut run = host_saying(
        tmp.path(),
        &ssh,
        &browser,
        url,
        &[TUNNEL_WINDOW, TUNNEL_OPEN],
        &[hold, ("FAKE_SSH_TAKEN", "1234")],
    );
    let line = run.first_line();
    let pids = tunnel_pids(&ssh);
    let made = ssh_calls(&ssh);
    assert_eq!(made.len(), 2, "{made:#?}");
    let at = made[1].iter().position(|a| a == "-R").unwrap();
    let port = made[1][at + 1]
        .strip_prefix("127.0.0.1:")
        .and_then(|f| f.strip_suffix(":localhost:1234"))
        .unwrap()
        .to_string();
    assert_eq!(
        line,
        format!(
            "{url} is open on {HOST} as http://localhost:{port}/x through a tunnel (port 1234 \
             could not be forwarded there) — closing its window there, or Ctrl-C here, closes it"
        )
    );
    run.signal(libc::SIGINT);
    let (status, err) = run.ended();
    assert_eq!(status.code(), Some(0), "{err}");
    all_gone(&pids);
}

/// Cues are matched exactly (09 §7, version skew): a line that is not one of the three — a cue
/// of a later sopen, a cue with more on its line, before it or after it (a space, a tab) — is
/// HOST's plain output, passed on in its place and never acted on; the real cues beside them
/// are still read.
#[test]
fn a_line_that_is_not_a_cue_passes_as_a_plain_line() {
    use sopen::url::{TUNNEL_OPEN, TUNNEL_WINDOW};
    let tmp = tempfile::tempdir().unwrap();
    let (browser, _) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let plain = [
        "sopen-tunnel-later",
        "sopen-tunnel-closed now",
        " sopen-tunnel-window",
        "SOPEN-TUNNEL-CLOSED",
        "sopen-tunnel-window ",
        "sopen-tunnel-window\t",
        "sopen-tunnel-open ",
        "sopen-tunnel-open\t",
        "sopen-tunnel-closed ",
        "sopen-tunnel-closed\t",
    ];
    let mut say = plain.to_vec();
    say.extend([TUNNEL_WINDOW, TUNNEL_OPEN]);
    let url = "http://127.0.0.1:1234/";
    let mut run = host_saying(
        tmp.path(),
        &ssh,
        &browser,
        url,
        &say,
        &[("FAKE_SOPEN_HOLD", "1")],
    );
    let mut lines = vec![run.first_line()];
    while lines.len() < plain.len() + 1 {
        lines.push(run.first_line());
    }
    let mut want: Vec<String> = plain.iter().map(|l| l.to_string()).collect();
    want.push(window_line(url));
    assert_eq!(lines, want);
    let pids = tunnel_pids(&ssh);
    // Not closed by a line that only looks like the closed cue: the tunnel stays.
    // A while, not a deadline (F-timing): nothing but time shows the tunnel staying, and one
    // that stays never fails here.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        run.guard.0.as_mut().unwrap().try_wait().unwrap().is_none(),
        "the run ended on a plain line"
    );
    run.signal(libc::SIGTERM);
    let (status, err) = run.ended();
    assert_eq!(status.code(), Some(0), "{err}");
    assert_eq!(run.to_end(), Vec::<String>::new());
    all_gone(&pids);
}

/// HOST's window closed (`sopen-tunnel-closed`): this side closes the tunnel at once, says so
/// and exits 0 — while HOST's half and ssh still run (without the cue it would wait for them
/// for good); when HOST's half ends at once after the cue and ssh with it (the cue is read after
/// the relay has drained, whatever HOST's code); and when ssh stays after HOST's half for the
/// browser's connections (without the cue: the grace, then exit 1). The exit code and the lines
/// tell these apart, no clock (F-timing): without the cue, a HOST's half that holds would keep
/// the run past [`end_of`]'s hang guard, and the other cases end without the closed line, or 3,
/// or 1.
#[test]
fn hosts_closed_cue_closes_the_tunnel_at_once_whether_ssh_stays_or_goes() {
    use sopen::url::{TUNNEL_CLOSED, TUNNEL_OPEN, TUNNEL_WINDOW};
    for (case, env) in [
        ("HOST's half holds", vec![("FAKE_SOPEN_HOLD", "1")]),
        ("HOST's half ends, ssh goes", vec![]),
        (
            "HOST's half ends 3, ssh goes",
            vec![("FAKE_SOPEN_EXIT", "3")],
        ),
        (
            "HOST's half ends, ssh stays",
            vec![("FAKE_SSH_LINGER", "1")],
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let (browser, _) = stand_in_browser(tmp.path());
        let ssh = FakeSsh::new(tmp.path());
        let mut run = host_saying(
            tmp.path(),
            &ssh,
            &browser,
            SECRET_URL,
            &[TUNNEL_WINDOW, TUNNEL_OPEN, TUNNEL_CLOSED],
            &env,
        );
        let first = run.first_line();
        let pids = tunnel_pids(&ssh);
        let (status, err) = run.ended();
        let mut lines = vec![first];
        lines.extend(run.to_end());
        assert_eq!(
            lines,
            [window_line(SECRET_SHOWN), closed_line(SECRET_SHOWN)],
            "{case}: {err}"
        );
        assert_eq!(status.code(), Some(0), "{case}: {err}");
        assert!(!err.contains("sopen: "), "{case}: {err}");
        no_secrets(&err);
        all_gone(&pids);
    }
}

/// Any other end of HOST's half keeps today's rule (09 §7), the window cue or not: HOST's own
/// code when ssh goes with it, and the tunnel closed with an error when ssh stays.
#[test]
fn hosts_end_without_the_closed_cue_keeps_todays_rule() {
    use sopen::url::{TUNNEL_OPEN, TUNNEL_WINDOW};
    let url = "http://127.0.0.1:1234/";
    for say in [vec![TUNNEL_OPEN], vec![TUNNEL_WINDOW, TUNNEL_OPEN]] {
        let opened = match say.len() {
            1 => format!("{url} is open on {HOST} through a tunnel — Ctrl-C closes it"),
            _ => window_line(url),
        };
        let tmp = tempfile::tempdir().unwrap();
        let (browser, _) = stand_in_browser(tmp.path());
        let ssh = FakeSsh::new(tmp.path());
        let mut run = host_saying(
            tmp.path(),
            &ssh,
            &browser,
            url,
            &say,
            &[("FAKE_SOPEN_EXIT", "4")],
        );
        assert_eq!(run.first_line(), opened, "{say:?}");
        let pids = tunnel_pids(&ssh);
        let (status, err) = run.ended();
        assert_eq!(status.code(), Some(4), "{say:?}: {err}");
        assert_eq!(run.to_end(), Vec::<String>::new(), "{say:?}");
        all_gone(&pids);

        let tmp = tempfile::tempdir().unwrap();
        let ssh = FakeSsh::new(tmp.path());
        let mut run = host_saying(
            tmp.path(),
            &ssh,
            &browser,
            url,
            &say,
            &[("FAKE_SSH_LINGER", "1")],
        );
        assert_eq!(run.first_line(), opened, "{say:?}");
        let pids = tunnel_pids(&ssh);
        let (status, err) = run.ended();
        assert_eq!(status.code(), Some(1), "{say:?}: {err}");
        assert!(
            err.contains(&format!(
                "sopen: sopen on {HOST} ended while ssh stayed for the browser's connections; \
                 the tunnel to {url} is closed"
            )),
            "{say:?}: {err}"
        );
        all_gone(&pids);
    }
}

/// This side's own lines are written as HOST's plain ones are, a write error ignored: with its
/// output gone (`sopen … | head -1`), the open and closed lines are no panic — HOST's window
/// closed still ends the run with 0 (09 §7, as HOST's cues). HOST's half holds until its input
/// ends, which this side holds: only the closed cue ends the run, and its wait is a hang guard
/// ([`end_of`]), no clock deciding it (F-timing).
#[test]
fn the_tunnels_lines_on_a_closed_output_are_no_panic() {
    use sopen::url::{TUNNEL_CLOSED, TUNNEL_OPEN, TUNNEL_WINDOW};
    let tmp = tempfile::tempdir().unwrap();
    let (browser, _) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let say = [TUNNEL_WINDOW, TUNNEL_OPEN, TUNNEL_CLOSED].join("\n");
    let mut cmd = tunnelled_command(
        tmp.path(),
        &ssh,
        &browser,
        &["--browser", SECRET_URL],
        &[
            ("SOPEN_TARGET_BIN", ssh.sopen.to_str().unwrap()),
            ("FAKE_SOPEN_SAY", &say),
            ("FAKE_SOPEN_HOLD", "1"),
        ],
    );
    // A pipe whose reader is gone before sopen starts: every write to it fails (EPIPE).
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    cmd.stdout(writer);
    let mut guard = Reaped(Some(cmd.spawn().unwrap()));
    drop(cmd);
    let stderr = collected(guard.0.as_mut().unwrap().stderr.take());
    let (status, err) = end_of(&mut guard, &stderr);
    assert_eq!(status.code(), Some(0), "{err}");
    assert!(!err.contains("panicked"), "{err}");
    all_gone(&tunnel_pids(&ssh));
}

/// What this side prints keeps HOST's order (09 §7): HOST's lines coming apart in time, the open
/// line stands where the open cue was, HOST's plain line after it, the closed line last. In one
/// burst a plain line after the open cue may come out before the open line — the relay writes
/// it at once, the open line waits for the next 20 ms poll, as before 09 — so there only what is
/// ordered is held: a plain line before the open cue comes before the open line, and the closed
/// line comes last, after every plain line.
#[test]
fn the_tunnels_output_keeps_hosts_order() {
    use sopen::url::{TUNNEL_CLOSED, TUNNEL_OPEN, TUNNEL_WINDOW};
    let url = "http://127.0.0.1:1234/";
    let said = "a plain line of HOST's own";
    let before = "a plain line before the cues";
    for (say, pace) in [
        (
            vec![TUNNEL_WINDOW, TUNNEL_OPEN, said, TUNNEL_CLOSED],
            Some("1"),
        ),
        (
            vec![before, TUNNEL_WINDOW, TUNNEL_OPEN, said, TUNNEL_CLOSED],
            None,
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let (browser, _) = stand_in_browser(tmp.path());
        let ssh = FakeSsh::new(tmp.path());
        let mut env = vec![("FAKE_SOPEN_HOLD", "1")];
        env.extend(pace.map(|p| ("FAKE_SOPEN_PACE", p)));
        let mut run = host_saying(tmp.path(), &ssh, &browser, url, &say, &env);
        let first = run.first_line();
        let pids = tunnel_pids(&ssh);
        let (status, err) = run.ended();
        let mut lines = vec![first];
        lines.extend(run.to_end());
        assert_eq!(status.code(), Some(0), "{say:?}: {err}");
        match pace {
            Some(_) => assert_eq!(
                lines,
                [window_line(url), said.to_string(), closed_line(url)],
                "{say:?}"
            ),
            None => {
                assert_eq!(lines.len(), 4, "{lines:?}");
                assert_eq!(lines[0], before, "{lines:?}");
                assert_eq!(lines[3], closed_line(url), "{lines:?}");
                let mut middle = lines[1..3].to_vec();
                middle.sort();
                let mut want = vec![window_line(url), said.to_string()];
                want.sort();
                assert_eq!(middle, want, "{lines:?}");
            }
        }
        all_gone(&pids);
    }
}

/// Without `--browser`: HOST's half is given none (`--here --hold-until-eof -- URL`) and a HOST
/// that says only the open cue gets today's line, Ctrl-C ending it with 0; an address passed as
/// it is goes as `--here -- URL`.
#[test]
fn without_browser_host_is_given_no_browser_flag() {
    use sopen::url::TUNNEL_OPEN;
    let tmp = tempfile::tempdir().unwrap();
    let (browser, calls) = stand_in_browser(tmp.path());
    let ssh = FakeSsh::new(tmp.path());
    let bin = ssh.sopen.to_str().unwrap();
    let mut run = Tunnelled::start_with(
        tmp.path(),
        &ssh,
        &browser,
        &[SECRET_URL],
        &[
            ("SOPEN_TARGET_BIN", bin),
            ("FAKE_SOPEN_SAY", TUNNEL_OPEN),
            ("FAKE_SOPEN_HOLD", "1"),
        ],
    );
    assert_eq!(
        run.first_line(),
        format!("{SECRET_SHOWN} is open on {HOST} through a tunnel — Ctrl-C closes it")
    );
    let pids = tunnel_pids(&ssh);
    assert_eq!(
        ssh.sopen_argv().unwrap(),
        ["--here", "--hold-until-eof", "--", SECRET_URL]
    );
    run.signal(libc::SIGTERM);
    let (status, err) = run.ended();
    assert_eq!(status.code(), Some(0), "{err}");
    all_gone(&pids);

    ssh.forget();
    let url = "https://example.com/a?b";
    let out = sopen(
        tmp.path(),
        &["--target", HOST, url],
        &[
            ("PATH", ssh.path.as_str()),
            ("SOPEN_TARGET_BIN", bin),
            ("SOPEN_BROWSER", browser.to_str().unwrap()),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(ssh.sopen_argv().unwrap(), ["--here", "--", url]);
    let argv = ssh.argv().unwrap();
    assert_eq!(
        argv[argv.len() - 3..],
        [q("sopen"), q("--"), q(url)],
        "{argv:#?}"
    );
    // The stand-in HOST opened nothing.
    assert!(browser_calls(&calls).is_empty());
}

/// `sopen channel` and `sopen update` are commands (spec §4b): their help parses, and a file or
/// folder of that name is given as `./channel`, as `./config` is.
#[test]
fn channel_and_update_are_commands_and_a_file_of_that_name_is_dot_slash() {
    let tmp = tempfile::tempdir().unwrap();
    for (args, usage) in [
        (&["channel", "--help"][..], "Usage: sopen channel [CHANNEL]"),
        (&["update", "--help"], "Usage: sopen update"),
    ] {
        let out = sopen(tmp.path(), args, &[]);
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        let help = text(&out.stdout);
        assert!(help.lines().any(|l| l.trim() == usage), "{help}");
        assert!(help.contains("Homebrew"), "{help}");
    }
    let bad = sopen(tmp.path(), &["channel", "beta"], &[]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
    for name in ["channel", "update"] {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "text").unwrap();
        let mut cmd = sopen_command(tmp.path());
        cmd.current_dir(tmp.path())
            .args([format!("./{name}")])
            .env("SOPEN_LIST", "1");
        let out = finished(cmd, &format!("sopen ./{name}"));
        assert!(out.status.success(), "{name}: {}", text(&out.stderr));
        let listed = text(&out.stdout);
        let real = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(listed.lines().next(), real.to_str(), "{listed}");
    }
}

/// A sopen brew did not install — this test's own build — never runs brew (spec §4b): `sopen
/// update` and a switch refuse with the install line, `sopen channel` answers from the build
/// marker, which for a `dev` build is no channel. A stand-in `brew` first on PATH records any
/// call.
#[test]
fn a_build_brew_did_not_install_refuses_update_and_switch_and_runs_no_brew() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let record = tmp.path().join("brew-calls");
    write_stub(
        bin.join("brew"),
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 1\n",
            record.display()
        ),
    );
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let run = |args: &[&str]| sopen(tmp.path(), args, &[("PATH", path.as_str())]);
    let dev = sopen::channel::marker_channel(sopen::build_channel()).is_none();
    let why = if dev {
        "it is a dev build"
    } else {
        "it does not run from a sopen keg in brew's Cellar"
    };
    let refusal = format!(
        "sopen: this sopen was not installed by brew ({why}); install it with: brew install \
         2lab-ai/tap/sopen-preview\n"
    );
    for args in [
        &["update"][..],
        &["channel", "stable"],
        &["channel", "preview"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert_eq!(text(&out.stderr), refusal, "{args:?}");
        assert_eq!(text(&out.stdout), "", "{args:?}");
    }
    let out = run(&["channel"]);
    if dev {
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            text(&out.stderr),
            "sopen: this sopen has no channel: it was not installed by brew and its build \
             marker is dev\n"
        );
    } else {
        assert!(out.status.success(), "{}", text(&out.stderr));
        let line = text(&out.stdout);
        assert!(
            line.ends_with(" (via build marker (not installed by brew))\n"),
            "{line}"
        );
    }
    assert!(
        !record.exists(),
        "brew ran: {}",
        std::fs::read_to_string(&record).unwrap_or_default()
    );
}

// ---------------------------------------------------------------------------------------------
// ED-route (`.prd/12-editor.md` §11, E29, E33, ER-1): a text file opens xtools's editor, ending
// with it. No test runs a plain `sopen <text>` on a terminal on macOS, where it opens a window
// (`gui::display_available` is always true there): the window's route is `text_run`'s rows
// (`src/main.rs`) and the browser kit's (`src/gui/browser/tests/s7.rs`); a plain run on a
// terminal here is Linux's, with no display. Every run is `--here`, under `SOPEN_CONFIG` of its
// own home ([`isolated`]).

/// `cmd` run to its end on a terminal of its own: a pty of 100×30 (`TERM` set) that is the
/// child's controlling terminal, its output and its standard error — and its input, unless
/// `input` is `false` (then nothing: `< /dev/null`). The master is read on a thread, so nothing
/// the child writes waits, until the child — the slave's last holder — is gone. The exit status
/// and what reached the terminal; one deadline, [`RUN_LIMIT`], as [`finished`].
fn on_a_terminal(cmd: Command, input: bool, what: &str) -> (std::process::ExitStatus, String) {
    on_a_terminal_of((100, 30), cmd, input, what)
}

/// [`on_a_terminal`] on a pty of `cols` × `rows`.
fn on_a_terminal_of(
    size: (u16, u16),
    cmd: Command,
    input: bool,
    what: &str,
) -> (std::process::ExitStatus, String) {
    let (mut guard, master) = started_on_a_terminal(size, cmd, input);
    let shown = collected(Some(std::fs::File::from(master)));
    let deadline = std::time::Instant::now() + RUN_LIMIT;
    let status = loop {
        if let Some(status) = guard.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what} did not end within {RUN_LIMIT:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    guard.0 = None;
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let shown = shown
        .recv_timeout(left)
        .unwrap_or_else(|_| panic!("{what} exited, but its terminal did not hang up"));
    (status, String::from_utf8_lossy(&shown).into_owned())
}

/// `cmd` started on a pty of its own of `cols` × `rows` ([`on_a_terminal`]), and that pty's master.
fn started_on_a_terminal(
    (cols, rows): (u16, u16),
    mut cmd: Command,
    input: bool,
) -> (Reaped, std::os::fd::OwnedFd) {
    use std::os::fd::{FromRawFd as _, OwnedFd};
    use std::os::unix::process::CommandExt as _;
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: out-pointers to two live ints and a live size; no name or termios asked for. The
    // size goes as a raw pointer: glibc takes `*const winsize`, macOS `*mut`.
    let made = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut size,
        )
    };
    assert_eq!(made, 0, "openpty: {}", std::io::Error::last_os_error());
    for fd in [master, slave] {
        // SAFETY: fcntl on a descriptor openpty just returned: another test's child does not
        // inherit it.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: the two descriptors openpty returned, owned here from now on.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    let end = || std::process::Stdio::from(slave.try_clone().unwrap());
    match input {
        true => cmd.stdin(end()),
        false => cmd.stdin(std::process::Stdio::null()),
    };
    cmd.stdout(end())
        .stderr(end())
        .env("TERM", "xterm-256color");
    // SAFETY: setsid and ioctl are async-signal-safe; by then the slave is the child's output.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 || libc::ioctl(1, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = cmd.spawn().unwrap();
    // The child holds the slave now: once it is gone, the master's reads end.
    drop(cmd);
    drop(slave);
    (Reaped(Some(child)), master)
}

/// A folder `project` in `home` holding `notes.txt` (`plain notes`): the file.
fn er_notes(home: &Path) -> PathBuf {
    let dir = home.join("project");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("notes.txt");
    std::fs::write(&file, "plain notes\n").unwrap();
    file
}

/// ER-1 (E33, 10 T39 for text): `sopen --tui --here <text>` opens xtools with the editor on the
/// file at once (the first settled screen, `SOPEN_CELLS`); Esc ends xtools with status 0, before
/// any receipt is taken; typed text, Esc and Save in the prompt (focus on Cancel, three to the
/// left) write the file and end with 0; F4 to the viewer, then Esc to the list, leaves xtools
/// running — its receipt is what ends it there.
#[test]
fn er1_sopen_tui_text_opens_the_editor_and_esc_ends_with_0() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let cells = tmp.path().join("cells.txt");
    let run = |keys: Option<&str>| {
        let _ = std::fs::remove_file(&cells);
        let mut cmd = sopen_command(tmp.path());
        cmd.args(["--tui", "--here"])
            .arg(&file)
            .env("SOPEN_CELLS", &cells);
        if let Some(keys) = keys {
            cmd.env("SOPEN_KEYS", keys);
        }
        on_a_terminal(cmd, true, &format!("sopen --tui ({keys:?})"))
    };
    let (status, shown) = run(None);
    assert!(status.success(), "{shown}");
    let grid = std::fs::read_to_string(&cells).expect("its receipt");
    assert!(
        grid.contains("[■]") && grid.contains("notes.txt") && grid.contains("[Dir]"),
        "the editor at once:\n{grid}"
    );
    let (status, shown) = run(Some("Esc"));
    assert_eq!(status.code(), Some(0), "{shown}");
    assert!(!cells.exists(), "xtools ran on after the editor closed");
    let (status, shown) = run(Some("text:X,Esc,Left,Left,Left,Enter"));
    assert_eq!(status.code(), Some(0), "{shown}");
    assert!(!cells.exists(), "xtools ran on after the Save");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Xplain notes\n");
    let (status, shown) = run(Some("F4,Esc"));
    assert!(status.success(), "{shown}");
    let grid = std::fs::read_to_string(&cells).expect("still running: its receipt");
    assert!(!grid.contains("[■]"), "the editor is gone:\n{grid}");
}

/// ER-1: a stand-in `$EDITOR` caller — `sh` running `$EDITOR "$1"` as git does, then writing a
/// marker — with `EDITOR` the built sopen with `--tui --here`: the marker is written once sopen
/// has ended, and by then the file holds what was typed and saved, and no receipt was taken
/// (xtools ended with the editor, not after).
#[test]
fn er1_an_editor_caller_waits_until_the_editor_closes() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let cells = tmp.path().join("cells.txt");
    let marker = tmp.path().join("marker");
    let mut cmd = isolated(Command::new("/bin/sh"), tmp.path());
    cmd.arg("-c")
        .arg(r#"eval "$EDITOR \"\$1\""; echo "exit $?" > "$2"; cat "$1" >> "$2""#)
        .arg("caller")
        .arg(&file)
        .arg(&marker)
        .env(
            "EDITOR",
            format!("{} --tui --here", env!("CARGO_BIN_EXE_sopen")),
        )
        .env("SOPEN_KEYS", "text:X,F2,Esc")
        .env("SOPEN_CELLS", &cells);
    let (status, shown) = on_a_terminal(cmd, true, "an $EDITOR caller");
    assert!(status.success(), "{shown}");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        "exit 0\nXplain notes\n",
        "{shown}"
    );
    assert!(!cells.exists(), "xtools ran on after the editor closed");
}

/// ER-1 (E29, 12 E13): a text file above 256 MiB opens its viewer under `--tui`, not the editor,
/// and says §6.2's line first: the size, the limit and Shift+F4. The file is sparse past its
/// first lines.
#[test]
fn er1_a_text_above_256_mib_opens_its_viewer_with_the_line() {
    let tmp = tempfile::tempdir().unwrap();
    let big = tmp.path().join("big.txt");
    std::fs::write(&big, "line one\nline two\n".repeat(4096)).unwrap();
    let f = std::fs::OpenOptions::new().write(true).open(&big).unwrap();
    f.set_len(300 << 20).unwrap();
    drop(f);
    let cells = tmp.path().join("cells.txt");
    let mut cmd = sopen_command(tmp.path());
    cmd.args(["--tui", "--here"])
        .arg(&big)
        .env("SOPEN_CELLS", &cells);
    let (status, shown) = on_a_terminal(cmd, true, "sopen --tui on 300 MiB");
    assert!(status.success(), "{shown}");
    assert!(
        shown.contains("big.txt is 314.6 MB: the editor reads files of at most 256 MiB")
            && shown.contains("Shift+F4"),
        "{shown}"
    );
    let grid = std::fs::read_to_string(&cells).expect("its receipt");
    assert!(
        !grid.contains("[■]") && grid.contains("line one"),
        "the viewer:\n{grid}"
    );
}

/// ER-1, row 6 (10 §11): a `while read` loop runs sopen with its input a pipe — today's route,
/// the stand-in VS Code launcher, as before ED-route.
#[test]
fn er1_a_text_file_from_a_while_read_loop_goes_to_vs_code() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let code = tmp.path().join("code");
    let record = tmp.path().join("code-record");
    write_stub(&code, recording_stub(&record));
    let mut cmd = isolated(Command::new("/bin/sh"), tmp.path());
    cmd.arg("-c")
        .arg(r#"printf '%s\n' "$1" | while read -r f; do "$0" --here "$f" || exit 1; done"#)
        .arg(env!("CARGO_BIN_EXE_sopen"))
        .arg(&file)
        .env("SOPEN_CODE", &code);
    let out = finished(cmd, "sopen in a while read loop");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let real = std::fs::canonicalize(&file).unwrap();
    assert_eq!(recorded(&record).trim(), real.to_str().unwrap());
}

/// ER-1 on Linux with no display (12 §11, Tensions): a plain `sopen <text>` on a terminal opens
/// the editor in this terminal — typed, saved and left, status 0, the file holding it — never
/// the editor CLI (none here) nor `$EDITOR` (a stand-in that changes nothing).
#[cfg(target_os = "linux")]
#[test]
fn er1_without_a_display_sopen_text_is_the_tui_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let cells = tmp.path().join("cells.txt");
    let mut cmd = sopen_command(tmp.path());
    cmd.arg("--here")
        .arg(&file)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("SOPEN_ZED", "")
        .env_remove("VISUAL")
        .env("EDITOR", "true")
        .env("SOPEN_KEYS", "text:X,F2,Esc")
        .env("SOPEN_CELLS", &cells);
    let (status, shown) = on_a_terminal(cmd, true, "sopen <text> with no display");
    assert_eq!(status.code(), Some(0), "{shown}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "Xplain notes\n",
        "{shown}"
    );
    assert!(!cells.exists(), "xtools ran on after the editor closed");
}

/// ER-1, row 6 on a terminal (Linux, no display: a wrong route opens no window): input not a
/// terminal (`< /dev/null`), or `SOPEN_LIST` set with a terminal for both, keeps the stand-in VS
/// Code launcher.
#[cfg(target_os = "linux")]
#[test]
fn er1_row_6_on_a_terminal_keeps_vs_code() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let code = tmp.path().join("code");
    let record = tmp.path().join("code-record");
    write_stub(&code, recording_stub(&record));
    let real = std::fs::canonicalize(&file).unwrap();
    for (input, list) in [(false, None), (true, Some("1"))] {
        let _ = std::fs::remove_file(&record);
        let mut cmd = sopen_command(tmp.path());
        cmd.arg("--here")
            .arg(&file)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("SOPEN_CODE", &code);
        if let Some(list) = list {
            cmd.env("SOPEN_LIST", list);
        }
        let (status, shown) = on_a_terminal(cmd, input, "row 6 on a terminal");
        assert!(status.success(), "{input} {list:?}: {shown}");
        assert_eq!(recorded(&record).trim(), real.to_str().unwrap());
    }
}

/// ER-1, the self-invocation guard wired in (12 §11): from a pipe, with no VS Code or Zed and
/// `EDITOR` naming a program called `sopen` (a stand-in that only leaves a marker), sopen refuses
/// with its one line and exit 1, and runs nothing — `$EDITOR` there would take the same route
/// again. The stand-in is never sopen itself: no recursion can start here.
#[test]
fn er1_an_editor_that_is_sopen_is_refused_from_a_pipe() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let marker = tmp.path().join("marker");
    write_stub(
        bin.join("sopen"),
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    );
    let mut cmd = sopen_command(tmp.path());
    cmd.arg("--here")
        .arg(&file)
        .env("SOPEN_ZED", "")
        .env_remove("VISUAL")
        .env("EDITOR", format!("{} --tui", bin.join("sopen").display()));
    let out = finished(cmd, "sopen with EDITOR naming sopen");
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    let real = std::fs::canonicalize(&file).unwrap();
    assert_eq!(
        err,
        format!(
            "sopen: EDITOR is sopen, which would only run this again: this run opens no xtools \
             editor (no terminal, or SOPEN_LIST / SOPEN_AUTOSAVE / SOPEN_AUTOEXPORT) and neither \
             VS Code nor Zed can open {} here — set EDITOR to another editor\n",
            real.display()
        )
    );
    assert!(!marker.exists(), "the stand-in ran");
}

/// The longest a chain of `$EDITOR` sopens may take to end in [`er_bounded`]: a hard limit, its
/// whole process group killed past it (a loop of nested sopens never ends by itself).
const ER_CHAIN_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The marker refusal's words, which each refusing sopen writes once.
const ER_REENTRY: &str = "runs inside the terminal editor another sopen started";

/// `cmd` (no input, a pipe for its output) run in a process group of its own, at most
/// [`ER_CHAIN_LIMIT`]: past it, or as the test leaves, the whole group — every nested sopen and
/// `sh` it started — is killed and reaped, and the test fails. Its exit and its standard error.
fn er_bounded(mut cmd: Command, what: &str) -> (std::process::ExitStatus, String) {
    use std::os::unix::process::CommandExt as _;
    /// Kills the group on any way out, a panic included.
    struct Group(Option<std::process::Child>);
    impl Drop for Group {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                // SAFETY: the group this test made (`process_group(0)`): its leader's pid.
                unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
                let _ = child.wait();
            }
        }
    }
    cmd.process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut group = Group(Some(cmd.spawn().unwrap()));
    let err = collected(group.0.as_mut().unwrap().stderr.take());
    let deadline = std::time::Instant::now() + ER_CHAIN_LIMIT;
    let status = loop {
        if let Some(status) = group.0.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: the chain did not end within {ER_CHAIN_LIMIT:?} (a loop of sopens)"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    // The leader is reaped; what of its group is left goes with it.
    // SAFETY: the same group, its leader just reaped.
    unsafe { libc::killpg(group.0.as_ref().unwrap().id() as libc::pid_t, libc::SIGKILL) };
    group.0 = None;
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let err = err
        .recv_timeout(left)
        .unwrap_or_else(|_| panic!("{what}: its standard error did not end"));
    (status, String::from_utf8_lossy(&err).into_owned())
}

/// sopen on `notes.txt` from a pipe (row 6), no VS Code or Zed, `EDITOR` = `editor`: the
/// terminal-editor fallback, bounded ([`er_bounded`]).
fn er_editor_run(home: &Path, file: &Path, editor: &str) -> (std::process::ExitStatus, String) {
    let mut cmd = sopen_command(home);
    cmd.arg("--here")
        .arg(file)
        .env("SOPEN_ZED", "")
        .env_remove("VISUAL")
        .env("EDITOR", editor);
    er_bounded(cmd, &format!("EDITOR={editor}"))
}

/// [`er_editor_run`] with [`sopen::zed::IN_TERMINAL_EDITOR`] set to `marker`: a sopen started
/// under another sopen's terminal editor, or a stale marker.
fn er_marked_run(
    home: &Path,
    file: &Path,
    editor: &str,
    marker: &str,
) -> (std::process::ExitStatus, String) {
    let mut cmd = sopen_command(home);
    cmd.arg("--here")
        .arg(file)
        .env("SOPEN_ZED", "")
        .env_remove("VISUAL")
        .env("EDITOR", editor)
        .env(sopen::zed::IN_TERMINAL_EDITOR, marker);
    er_bounded(cmd, &format!("EDITOR={editor} under {marker}"))
}

/// The re-entry guard refuses a loop only — the same editor on the same file (12 §11). Under a
/// marker for another file with the same editor (a shell in that editor, editing another file),
/// for the same file with another editor, or one that does not read (a stale or foreign value),
/// the terminal editor (a stand-in that writes the file) runs and sopen ends 0. The marker of
/// this very run is refused, its line said, the stand-in not run: the control.
#[test]
fn er1_a_marker_for_another_run_is_no_loop() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let other = file.with_file_name("other.txt");
    std::fs::write(&other, "other\n").unwrap();
    let editor = tmp.path().join("ed-stand-in");
    write_stub(&editor, "#!/bin/sh\nprintf 'edited\\n' > \"$1\"\n");
    let editor = editor.to_str().unwrap();
    let marker = |depth: u32, editor: &str, path: &Path| {
        sopen::zed::terminal_editor_marker(depth, std::ffi::OsStr::new(editor), path)
    };
    for (why, value) in [
        ("another file, the same editor", marker(1, editor, &other)),
        ("the same file, another editor", marker(1, "vi", &file)),
        ("another file, three deep", marker(3, editor, &other)),
        ("a stale pid", "4242".to_string()),
        ("not hex", "1:zz:zz".to_string()),
    ] {
        std::fs::write(&file, "plain notes\n").unwrap();
        let (status, err) = er_marked_run(tmp.path(), &file, editor, &value);
        assert_eq!(status.code(), Some(0), "{why}: {err}");
        assert!(!err.contains(ER_REENTRY), "{why}: {err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "edited\n", "{why}");
    }
    std::fs::write(&file, "plain notes\n").unwrap();
    let (status, err) = er_marked_run(tmp.path(), &file, editor, &marker(1, editor, &file));
    assert_eq!(status.code(), Some(1), "{err}");
    assert!(
        err.contains(ER_REENTRY) && err.contains("same editor"),
        "{err}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "plain notes\n");
    // Four deep, another file: the depth's own line, the stand-in not run.
    let (status, err) = er_marked_run(tmp.path(), &file, editor, &marker(4, editor, &other));
    assert_eq!(status.code(), Some(1), "{err}");
    assert!(err.contains(ER_DEEP), "{err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "plain notes\n");
}

/// The depth refusal's words at the cap (`sopen::zed::MAX_DEPTH`, 4).
const ER_DEEP: &str = "sopen is 4 terminal editors deep";

/// ER-1, the re-entry guard's depth cap (12 §11): a wrapper `$EDITOR` that runs sopen on the
/// other of two files each time — notes, other, notes, … — never repeats the last editor and file
/// a marker names; it is counted, a line each run, and holds back from its twentieth so a guard
/// that fails still ends. It runs four times: the sopen under its fourth refuses, four terminal
/// editors deep, with the depth's line, and the chain ends exit 1 within its hard limit.
#[test]
fn er1_a_cycle_over_two_files_stops_four_deep() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let dir = file.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("other.txt"), "other\n").unwrap();
    let count = tmp.path().join("count");
    let wrapper = tmp.path().join("alternate");
    write_stub(
        &wrapper,
        format!(
            "#!/bin/sh\necho run >> '{c}'\n[ \"$(wc -l < '{c}')\" -ge 20 ] && exit 9\n\
             case \"$1\" in *notes.txt) o=other.txt ;; *) o=notes.txt ;; esac\n\
             exec '{s}' --here '{d}'/\"$o\"\n",
            c = count.display(),
            d = dir.display(),
            s = env!("CARGO_BIN_EXE_sopen")
        ),
    );
    let (status, err) = er_editor_run(tmp.path(), &file, wrapper.to_str().unwrap());
    let runs = std::fs::read_to_string(&count).unwrap_or_default();
    assert_eq!(runs.lines().count(), 4, "the wrapper ran {runs:?}: {err}");
    assert_eq!(status.code(), Some(1), "{err}");
    assert_eq!(err.matches(ER_DEEP).count(), 1, "{err}");
    assert!(!err.contains(ER_REENTRY), "{err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "plain notes\n");
}

/// ER-1, the re-entry guard (12 §11): `EDITOR='env <sopen>'` — the name check sees `env`, `sh`
/// starts sopen — and a quoted path with a space to a link of sopen — the name check sees half a
/// path — each start one nested sopen, which finds the marker its parent set and refuses with
/// its line, exit 1: the chain stops there, within its hard limit.
#[test]
fn er1_reentry_stops_env_sopen_and_a_quoted_link_at_one_nested_sopen() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let tools = tmp.path().join("my tools");
    std::fs::create_dir(&tools).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_sopen"), tools.join("ed")).unwrap();
    let quoted = format!("\"{}\"", tools.join("ed").display());
    let env_sopen = format!("env {}", env!("CARGO_BIN_EXE_sopen"));
    for editor in [env_sopen.as_str(), quoted.as_str()] {
        let (status, err) = er_editor_run(tmp.path(), &file, editor);
        assert_eq!(status.code(), Some(1), "{editor}: {err}");
        assert_eq!(err.matches(ER_REENTRY).count(), 1, "{editor}: {err}");
        assert!(err.contains("exited with"), "{editor}: {err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "plain notes\n");
    }
}

/// ER-1, the re-entry guard (12 §11): a wrapper script that execs sopen — counted, a line each
/// time it runs, and holding back from the sixth on, so a guard that fails still ends — runs
/// once: its sopen refuses with the marker's line, exit 1.
#[test]
fn er1_reentry_stops_a_wrapper_that_execs_sopen_at_one_nested_sopen() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let count = tmp.path().join("count");
    let wrapper = tmp.path().join("edit-wrapper");
    write_stub(
        &wrapper,
        format!(
            "#!/bin/sh\necho run >> '{c}'\n[ \"$(wc -l < '{c}')\" -gt 5 ] && exit 9\nexec '{s}' \"$@\"\n",
            c = count.display(),
            s = env!("CARGO_BIN_EXE_sopen")
        ),
    );
    let (status, err) = er_editor_run(tmp.path(), &file, wrapper.to_str().unwrap());
    let runs = std::fs::read_to_string(&count).unwrap_or_default();
    assert_eq!(runs.lines().count(), 1, "the wrapper ran {runs:?}: {err}");
    assert_eq!(status.code(), Some(1), "{err}");
    assert_eq!(err.matches(ER_REENTRY).count(), 1, "{err}");
}

/// The re-entry guard refuses sopen only: an unrelated editor whose name holds `sopen`
/// (`mysopen-ed`, a stand-in that writes the file) runs, and sopen ends with 0, the file edited.
#[test]
fn er1_an_editor_named_like_sopen_but_not_sopen_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let file = er_notes(tmp.path());
    let editor = tmp.path().join("mysopen-ed");
    write_stub(&editor, "#!/bin/sh\nprintf 'edited\\n' > \"$1\"\n");
    let (status, err) = er_editor_run(tmp.path(), &file, editor.to_str().unwrap());
    assert_eq!(status.code(), Some(0), "{err}");
    assert!(!err.contains(ER_REENTRY), "{err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "edited\n");
}

/// ER-1 (12 §11) in a folder that cannot be listed (`chmod 311`): `sopen --tui --here` on a
/// readable text there opens the editor on its path, and the typed, saved text is in the file
/// once Esc has ended xtools with 0 — before, the start waited for a listing, the screen showed
/// an empty list, and an `EDITOR=sopen` caller went on with the file unedited.
#[test]
fn er1_a_text_in_a_folder_that_cannot_be_listed_opens_the_editor() {
    use std::os::unix::fs::PermissionsExt as _;
    /// The folder readable again however the test leaves, so the temp dir goes.
    struct Readable(PathBuf);
    impl Drop for Readable {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("locked");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("f.txt");
    std::fs::write(&file, "plain notes\n").unwrap();
    let _readable = Readable(dir.clone());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o311)).unwrap();
    if std::fs::read_dir(&dir).is_ok() {
        // Root reads any folder: nothing to show here.
        return;
    }
    let cells = tmp.path().join("cells.txt");
    let mut cmd = sopen_command(tmp.path());
    cmd.args(["--tui", "--here"])
        .arg(&file)
        .env("SOPEN_KEYS", "text:X,F2,Esc")
        .env("SOPEN_CELLS", &cells);
    let (status, shown) = on_a_terminal(cmd, true, "sopen --tui in an unlistable folder");
    assert_eq!(status.code(), Some(0), "{shown}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "Xplain notes\n",
        "{shown}"
    );
    assert!(!cells.exists(), "xtools ran on after the editor closed");
}

// ---------------------------------------------------------------------------------------------
// ED-new (`.prd/12-editor.md` §11, §16, E47): `sopen <path>` where nothing is at the path and its
// folder is one opens xtools's editor on an empty buffer, as ED-route's start; its first Save
// creates the file. Run under `--tui --here` on a pty, as ER-1's tests are.

/// Every journal folder under `dir` (`<name>.journal-<stamp>-<hex>`, 07 §3), at any depth.
fn journals_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().contains(".journal-") {
            found.push(path.clone());
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            found.extend(journals_under(&path));
        }
    }
    found
}

/// `sopen --tui --here <file>` on a pty, `SOPEN_KEYS` `keys` played, the umask 027 in the child
/// (so a file it creates is 0640): its exit and what reached the terminal.
fn ed_new_run(home: &Path, file: &Path, keys: Option<&str>) -> (std::process::ExitStatus, String) {
    use std::os::unix::process::CommandExt as _;
    let mut cmd = sopen_command(home);
    cmd.args(["--tui", "--here"])
        .arg(file)
        .env("SOPEN_CELLS", home.join("cells.txt"));
    if let Some(keys) = keys {
        cmd.env("SOPEN_KEYS", keys);
    }
    // SAFETY: umask is async-signal-safe and touches nothing but the child's own mask.
    unsafe {
        cmd.pre_exec(|| {
            libc::umask(0o027);
            Ok(())
        });
    }
    on_a_terminal(cmd, true, &format!("sopen --tui on a new file ({keys:?})"))
}

/// `sopen --tui --here <file>` on a pty under `state` (`SOPEN_STATE`, when given), with
/// `SOPEN_CELLS` set, its standard error written to a file by the `sh` that execs it — not the
/// pty, whose output a run that ends at once may never hand over on macOS: its exit, that
/// standard error, and whether a receipt was taken (xtools opened).
fn ed_new_error(
    home: &Path,
    file: &Path,
    state: Option<&str>,
) -> (std::process::ExitStatus, String, bool) {
    let err = home.join("stderr.txt");
    let cells = home.join("cells.txt");
    let _ = std::fs::remove_file(&cells);
    let mut cmd = isolated(Command::new("/bin/sh"), home);
    cmd.arg("-c")
        .arg(r#"exec "$0" --tui --here "$1" 2>"$2""#)
        .arg(env!("CARGO_BIN_EXE_sopen"))
        .arg(file)
        .arg(&err)
        .env("SOPEN_CELLS", &cells);
    if let Some(state) = state {
        cmd.env("SOPEN_STATE", state);
    }
    let (status, _) = on_a_terminal(
        cmd,
        true,
        &format!("sopen --tui on {} ({state:?})", file.display()),
    );
    let said = std::fs::read_to_string(&err).unwrap_or_default();
    (status, said, cells.exists())
}

/// The error a path that names nothing was before ED-new: `sopen: <path>: no such file or
/// directory: <the system's reason>`, one line.
fn ed_new_was_the_error(said: &str, path: &Path) -> bool {
    said.starts_with(&format!(
        "sopen: {}: no such file or directory: ",
        path.display()
    )) && said.lines().count() == 1
}

/// ED-new (E47): `sopen --tui --here new.txt` where nothing is at the path opens the editor at once
/// on an empty buffer, saying it is new; Esc ends xtools with 0, and leaves no file and no journal.
#[test]
fn ed_new_a_path_that_names_nothing_opens_the_editor_and_esc_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("project");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("new.txt");
    let cells = tmp.path().join("cells.txt");
    let (status, shown) = ed_new_run(tmp.path(), &file, None);
    assert_eq!(status.code(), Some(0), "{shown}");
    let grid = std::fs::read_to_string(&cells).expect("its receipt");
    assert!(
        grid.contains("[■]") && grid.contains("new.txt") && grid.contains("is new"),
        "the editor at once, saying the file is new:\n{grid}"
    );
    assert!(!file.exists(), "the receipt created nothing");
    let _ = std::fs::remove_file(&cells);
    let (status, shown) = ed_new_run(tmp.path(), &file, Some("Esc"));
    assert_eq!(status.code(), Some(0), "{shown}");
    assert!(!cells.exists(), "xtools ran on after the editor closed");
    assert!(!file.exists(), "Esc on an untouched new file makes none");
    assert_eq!(
        journals_under(&tmp.path().join("cache")),
        Vec::<PathBuf>::new()
    );
}

/// ED-new (E47): typed, saved (F2) and left, the new file holds the text, with 0666 minus the
/// umask (027 → 0640); saved untouched, it is an empty file. Each ends with 0 and leaves no journal.
#[test]
fn ed_new_the_first_save_creates_the_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("hi.txt");
    let (status, shown) = ed_new_run(tmp.path(), &file, Some("text:hi,F2,Esc"));
    assert_eq!(status.code(), Some(0), "{shown}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hi", "{shown}");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o640, "0666 minus the umask 027");
    let empty = tmp.path().join("empty.txt");
    let (status, shown) = ed_new_run(tmp.path(), &empty, Some("F2,Esc"));
    assert_eq!(status.code(), Some(0), "{shown}");
    assert_eq!(std::fs::read(&empty).unwrap(), b"", "{shown}");
    assert!(
        !tmp.path().join("cells.txt").exists(),
        "xtools ended with the editor"
    );
    assert_eq!(
        journals_under(&tmp.path().join("cache")),
        Vec::<PathBuf>::new()
    );
}

/// ED-new keeps every other missing path the error it was (12 §11): a folder that does not exist,
/// a folder that is a file, a name that is no text (`.png`), a path ending in `/`, a link that
/// names nothing — exit 1, the path and `no such file or directory`, nothing created.
#[test]
fn ed_new_any_other_missing_path_is_the_error_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("plain");
    std::fs::write(&plain, "x").unwrap();
    let dangling = tmp.path().join("dangling.txt");
    std::os::unix::fs::symlink(tmp.path().join("nowhere.txt"), &dangling).unwrap();
    let cases = [
        tmp.path().join("missing").join("new.txt"),
        plain.join("new.txt"),
        tmp.path().join("new.png"),
        tmp.path().join("folder.txt/"),
        dangling.clone(),
    ];
    for path in cases {
        let (status, said, opened) = ed_new_error(tmp.path(), &path, None);
        assert_eq!(status.code(), Some(1), "{}: {said}", path.display());
        assert!(
            ed_new_was_the_error(&said, &path),
            "{}: {said}",
            path.display()
        );
        assert!(!opened, "{}", path.display());
    }
    assert!(!tmp.path().join("new.png").exists() && !tmp.path().join("folder.txt").exists());
    assert!(
        !tmp.path().join("nowhere.txt").exists(),
        "nothing behind the link"
    );
}

/// ED-new on Linux with no display (12 §11): a plain `sopen <new path>` on a terminal is the TUI
/// editor — typed, saved and left, status 0, the file created holding it.
#[cfg(target_os = "linux")]
#[test]
fn ed_new_without_a_display_sopen_new_path_is_the_tui_editor() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("new.txt");
    let cells = tmp.path().join("cells.txt");
    let mut cmd = sopen_command(tmp.path());
    cmd.arg("--here")
        .arg(&file)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("SOPEN_ZED", "")
        .env_remove("VISUAL")
        .env("EDITOR", "true")
        .env("SOPEN_KEYS", "text:X,F2,Esc")
        .env("SOPEN_CELLS", &cells);
    let (status, shown) = on_a_terminal(cmd, true, "sopen <new path> with no display");
    assert_eq!(status.code(), Some(0), "{shown}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "X", "{shown}");
    assert!(!cells.exists(), "xtools ran on after the editor closed");
}

/// ED-new from a pipe (row 6): with no terminal the run is 01 A2's, which a new path never took
/// — today's error, exit 1, no stand-in editor run and nothing created.
#[test]
fn ed_new_from_a_pipe_is_the_error_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("new.txt");
    let code = tmp.path().join("code");
    let record = tmp.path().join("code-record");
    write_stub(&code, recording_stub(&record));
    let mut cmd = sopen_command(tmp.path());
    cmd.arg("--here").arg(&file).env("SOPEN_CODE", &code);
    let out = finished(cmd, "sopen <new path> from a pipe");
    let err = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("no such file or directory"), "{err}");
    assert!(!record.exists() && !file.exists());
}

/// ED-new keeps a run whose `SOPEN_STATE` names its own entry (`open=` or `edit=`) the error it
/// was (12 §11): `--tui --here` on a path that names nothing under such a state ends with exit 1
/// and the path's error, nothing opened (no receipt taken) and nothing made.
#[test]
fn ed_new_a_state_naming_its_own_entry_keeps_the_error() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("new.txt");
    for state in ["open=other.txt", "edit=other.txt"] {
        let (status, said, opened) = ed_new_error(tmp.path(), &file, Some(state));
        assert_eq!(status.code(), Some(1), "{state}: {said}");
        assert!(ed_new_was_the_error(&said, &file), "{state}: {said}");
        assert!(!opened, "{state}: nothing opened");
        assert!(!file.exists(), "{state}");
    }
}

// ---------------------------------------------------------------------------------------------
// TP-kitty (`.prd/10-tui.md` §8, §17's TP-kitty row): a picture drawn in the terminal through
// kitty's graphics protocol, in-band. The pty has no terminal behind it — nothing answers the
// probe — so `SOPEN_PICTURES=kitty` picks the protocol; the stream sopen writes is read back.

/// One kitty graphics command sopen wrote (`ESC _ G <keys> [; <payload>] ESC \`): its keys and
/// the cell the cursor was last moved to before it (1-based, as `CSI row ; col H` names it).
#[derive(Debug, Clone)]
struct Graphic {
    keys: String,
    at: (u16, u16),
    /// Where in the stream it starts.
    offset: usize,
}

impl Graphic {
    /// The value of key `k` (`a`, `i`, `c`, …).
    fn get(&self, k: &str) -> Option<&str> {
        (self.keys.split(','))
            .find_map(|kv| kv.split_once('=').filter(|(key, _)| *key == k))
            .map(|(_, v)| v)
    }
}

/// The kitty graphics commands in `stream`, in order, each with the cursor's cell before it.
fn graphics(stream: &str) -> Vec<Graphic> {
    let mut out = vec![];
    let mut at = (1, 1);
    let mut i = 0;
    let b = stream.as_bytes();
    while i < b.len() {
        if b[i] == 0x1b && b.get(i + 1) == Some(&b'[') {
            let end = (i + 2..b.len()).find(|&k| (0x40..=0x7e).contains(&b[k]));
            let Some(end) = end else { break };
            if b[end] == b'H' {
                let params = &stream[i + 2..end];
                if let Some((r, c)) = params.split_once(';') {
                    if let (Ok(r), Ok(c)) = (r.parse(), c.parse()) {
                        at = (r, c);
                    }
                }
            }
            i = end + 1;
        } else if b[i] == 0x1b && b.get(i + 1) == Some(&b'_') {
            let end = stream[i..].find("\x1b\\").map(|k| i + k);
            let Some(end) = end else { break };
            let body = &stream[i + 2..end];
            if let Some(keys) = body.strip_prefix('G') {
                let keys = keys.split(';').next().unwrap_or("").to_string();
                out.push(Graphic {
                    keys,
                    at,
                    offset: i,
                });
            }
            i = end + 2;
        } else {
            i += 1;
        }
    }
    out
}

/// A folder holding `photo.png` (48×32) and `photo.jpg` (40×30).
fn tp_pictures(home: &Path) -> PathBuf {
    let dir = home.join("pictures");
    std::fs::create_dir(&dir).unwrap();
    let png = image::RgbImage::from_fn(48, 32, |x, y| {
        image::Rgb([(x * 5) as u8, (y * 7) as u8, 90])
    });
    png.save(dir.join("photo.png")).unwrap();
    let jpg = image::RgbImage::from_fn(40, 30, |x, y| {
        image::Rgb([200, (x * 6) as u8, (y * 8) as u8])
    });
    jpg.save(dir.join("photo.jpg")).unwrap();
    dir
}

/// `sopen --tui --here <pictures>` on a pty with `SOPEN_PICTURES=kitty`, the bar on the PNG,
/// `keys` played, ending at its `SOPEN_CELLS` receipt: the exit status and the stream.
fn tp_run(home: &Path, dir: &Path, keys: Option<&str>) -> (std::process::ExitStatus, String) {
    pictures_run(home, dir, "kitty", keys)
}

/// [`tp_run`] with `SOPEN_PICTURES=<pictures>` (empty: unset).
fn pictures_run(
    home: &Path,
    dir: &Path,
    pictures: &str,
    keys: Option<&str>,
) -> (std::process::ExitStatus, String) {
    let config = home.join("empty-config.toml");
    std::fs::write(&config, "").unwrap();
    let cells = home.join("cells.txt");
    let _ = std::fs::remove_file(&cells);
    let mut cmd = sopen_command(home);
    cmd.args(["--tui", "--here"])
        .arg(dir)
        .env("SOPEN_CONFIG", &config)
        .env("SOPEN_PICTURES", pictures)
        .env("SOPEN_STATE", "bar=photo.png")
        .env("SOPEN_CELLS", &cells);
    if let Some(keys) = keys {
        cmd.env("SOPEN_KEYS", keys);
    }
    on_a_terminal(
        cmd,
        true,
        &format!("sopen --tui on pictures ({pictures}, {keys:?})"),
    )
}

/// TP-kitty under a pty: the bar on a PNG — one transmit (`a=t`, RGBA zlib-compressed) and one
/// place (`a=p`) inside the preview's cells, the right half below the title row; Enter — a place
/// filling the view (from its left column, nearly all of its width); Esc — that picture deleted;
/// the end — every picture deleted before the alternate screen is left.
#[test]
fn tp_kitty_a_png_is_drawn_in_the_preview_and_the_view_and_deleted_on_leaving() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tp_pictures(tmp.path());
    // The preview.
    let (status, shown) = tp_run(tmp.path(), &dir, None);
    assert!(status.success(), "{shown:?}");
    let g = graphics(&shown);
    let sent: Vec<&Graphic> = g.iter().filter(|g| g.get("a") == Some("t")).collect();
    let placed: Vec<&Graphic> = g.iter().filter(|g| g.get("a") == Some("p")).collect();
    assert_eq!(sent.len(), 1, "one transmit: {g:?}");
    assert_eq!(placed.len(), 1, "one place: {g:?}");
    let (t, p) = (sent[0], placed[0]);
    assert_eq!(
        (t.get("f"), t.get("o"), t.get("q")),
        (Some("32"), Some("z"), Some("2")),
        "RGBA, zlib, no replies: {t:?}"
    );
    assert_eq!(t.get("i"), p.get("i"), "the place is of the image sent");
    assert!(t.offset < p.offset, "sent before it is placed");
    let (row, col) = p.at;
    assert!(
        col > 51 && row > 2 && row < 29,
        "inside the preview's cells (the right half of 100 columns): {p:?}"
    );
    let leave = shown.rfind("\x1b[?1049l").expect("the terminal left");
    let all = (g.iter()).filter(|g| g.get("a") == Some("d") && g.get("d") == Some("A"));
    let all: Vec<_> = all.collect();
    assert!(
        all.last().is_some_and(|d| d.offset < leave),
        "every picture deleted before the terminal is left: {g:?}"
    );
    // Enter: the view.
    let (status, shown) = tp_run(tmp.path(), &dir, Some("Enter"));
    assert!(status.success(), "{shown:?}");
    let g = graphics(&shown);
    let view = (g.iter().rev())
        .find(|g| g.get("a") == Some("p"))
        .expect("placed");
    let cols: u16 = view
        .get("c")
        .and_then(|c| c.parse().ok())
        .expect("its columns");
    assert!(
        view.at.1 <= 3 && cols >= 90,
        "the picture fills the view, from its left: {view:?}"
    );
    // Esc: back to the list — the view's picture deleted before the preview's is placed again,
    // not only at the end.
    let (status, shown) = tp_run(tmp.path(), &dir, Some("Enter,Esc"));
    assert!(status.success(), "{shown:?}");
    let g = graphics(&shown);
    let view = (g.iter())
        .position(|g| {
            g.get("a") == Some("p") && g.get("c").and_then(|c| c.parse::<u16>().ok()) >= Some(90)
        })
        .expect("the view's place");
    let id = g[view].get("i");
    let again = (g.iter().enumerate().skip(view + 1))
        .find(|(_, p)| p.get("a") == Some("p") && p.get("i") != id)
        .map(|(k, _)| k)
        .expect("the preview placed again after Esc");
    assert!(
        (g[view + 1..again].iter()).any(|d| d.get("a") == Some("d") && d.get("i") == id),
        "the view's picture deleted before the preview's is placed: {g:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// X7-draw2 (`.prd/10-tui.md` §8, §17's X7-draw2 row): iTerm2's inline images, sixel and half
// blocks, under a pty that answers nothing — `SOPEN_PICTURES` picks each, and with none the run
// is half blocks.

/// A picture sopen wrote into cells — a sixel or an iTerm2 image — and the cells it covers
/// (0-based): a sixel's pixels over 8 × 16 (the cell's size where nothing says it), an iTerm2
/// image's `width` × `height`.
#[derive(Debug, Clone)]
struct Written {
    sixel: bool,
    x: u16,
    y: u16,
    cols: u16,
    rows: u16,
}

/// The pictures written into cells in `stream`, in order, and the cells each still holds at the
/// stream's end: a glyph printed over a cell, `CSI 2 J` or leaving the alternate screen takes it
/// off (the model of a terminal that writes pictures into cells: a sixel's, as XTerm 390 does [M]).
fn written(stream: &str) -> (Vec<Written>, std::collections::HashMap<(u16, u16), usize>) {
    use unicode_width::UnicodeWidthChar as _;
    let mut out: Vec<Written> = vec![];
    let mut held = std::collections::HashMap::new();
    let (mut x, mut y) = (0u16, 0u16);
    let b = stream.as_bytes();
    let mut i = 0;
    let end_of = |from: usize, ends: &[&str]| {
        (ends.iter())
            .filter_map(|e| stream[from..].find(e).map(|k| (from + k, e.len())))
            .min()
    };
    type Held = std::collections::HashMap<(u16, u16), usize>;
    let write = |out: &mut Vec<Written>, held: &mut Held, w: Written| {
        for dy in 0..w.rows {
            for dx in 0..w.cols {
                held.insert((w.x + dx, w.y + dy), out.len());
            }
        }
        out.push(w);
    };
    while i < b.len() {
        if b[i] != 0x1b {
            let c = stream[i..].chars().next().unwrap();
            if !c.is_control() {
                let w = c.width().unwrap_or(1).max(1) as u16;
                for k in 0..w {
                    held.remove(&(x + k, y));
                }
                x += w;
            }
            i += c.len_utf8();
            continue;
        }
        match b.get(i + 1) {
            Some(b'[') => {
                let Some(end) = (i + 2..b.len()).find(|&k| (0x40..=0x7e).contains(&b[k])) else {
                    break;
                };
                let params = &stream[i + 2..end];
                match b[end] {
                    b'H' => {
                        if let Some((r, c)) = params.split_once(';') {
                            y = r.parse::<u16>().unwrap() - 1;
                            x = c.parse::<u16>().unwrap() - 1;
                        }
                    }
                    b'J' if params == "2" => held.clear(),
                    b'l' if params == "?1049" => held.clear(),
                    _ => {}
                }
                i = end + 1;
            }
            Some(b']') => {
                let Some((end, len)) = end_of(i, &["\x07", "\x1b\\"]) else {
                    break;
                };
                if let Some(keys) = stream[i + 2..end].strip_prefix("1337;File=") {
                    let keys = keys.split(':').next().unwrap();
                    let get = |k: &str| -> u16 {
                        (keys.split(';'))
                            .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
                            .and_then(|v| v.parse().ok())
                            .unwrap_or_else(|| panic!("{k} in {keys}"))
                    };
                    let (cols, rows) = (get("width"), get("height"));
                    let w = Written {
                        sixel: false,
                        x,
                        y,
                        cols,
                        rows,
                    };
                    write(&mut out, &mut held, w);
                }
                i = end + len;
            }
            Some(b'P') => {
                let Some((end, len)) = end_of(i, &["\x1b\\"]) else {
                    break;
                };
                let raster = (stream[i + 2..end].split_once("q\""))
                    .expect("a sixel's raster")
                    .1;
                let n: Vec<u32> = (raster.split('#').next().unwrap().split(';'))
                    .map(|n| n.parse().unwrap())
                    .collect();
                let w = Written {
                    sixel: true,
                    x,
                    y,
                    cols: n[2].div_ceil(8) as u16,
                    rows: n[3].div_ceil(16) as u16,
                };
                write(&mut out, &mut held, w);
                i = end + len;
            }
            Some(b'_') => {
                let Some((end, len)) = end_of(i, &["\x1b\\"]) else {
                    break;
                };
                i = end + len;
            }
            _ => i += 2,
        }
    }
    (out, held)
}

/// No kitty graphics command in `stream` but the start's query (`a=q`, the probe's).
fn no_kitty(stream: &str) -> bool {
    graphics(stream).iter().all(|g| g.get("a") == Some("q"))
}

/// The stream up to the erase leaving writes before the main screen comes back, where a picture
/// is written into cells: what the screen held at the end.
fn before_the_erase(stream: &str) -> &str {
    let left = stream.rfind("\x1b[?1049l").expect("the terminal left");
    let erased = stream[..left]
        .rfind("\x1b[0m\x1b[2J")
        .expect("erased first");
    &stream[..erased]
}

/// X7-draw2 under a pty, iTerm2's and sixel (`SOPEN_PICTURES=iterm2|sixel`): the bar on a PNG —
/// the picture written at the preview's cells (the right half below the title row; written
/// again or not, never elsewhere), every one of them holding it, no kitty command; Enter, Esc — the view's picture (from the frame's first
/// column, nearly all its width) printed over: no cell holds it, the preview's written again
/// after it; the end — the screen erased before the main screen is back, nothing left.
#[test]
fn x7_draw2_an_inline_png_in_the_preview_and_the_view_and_nothing_left() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tp_pictures(tmp.path());
    for pictures in ["iterm2", "sixel"] {
        let (status, shown) = pictures_run(tmp.path(), &dir, pictures, None);
        assert!(status.success(), "{pictures}: {shown:?}");
        assert!(no_kitty(&shown), "{pictures}: no kitty command");
        let (w, held) = written(before_the_erase(&shown));
        let p = w
            .last()
            .unwrap_or_else(|| panic!("{pictures}: a picture: {shown:?}"));
        for p in &w {
            assert_eq!(p.sixel, pictures == "sixel");
            assert!(
                p.x > 51 && p.y > 1 && p.y + p.rows < 29,
                "{pictures}: inside the preview's cells: {p:?}"
            );
        }
        assert_eq!(
            held.len(),
            usize::from(p.cols) * usize::from(p.rows),
            "{pictures}: every cell of the last one holds it"
        );
        let (_, after) = written(&shown);
        assert!(after.is_empty(), "{pictures}: nothing left at the end");
        // Enter, Esc.
        let (status, shown) = pictures_run(tmp.path(), &dir, pictures, Some("Enter,Esc"));
        assert!(status.success(), "{pictures}: {shown:?}");
        let (w, held) = written(before_the_erase(&shown));
        let view = (w.iter().position(|w| w.cols >= 90))
            .unwrap_or_else(|| panic!("{pictures}: the view's picture: {w:?}"));
        assert!(w[view].x == 1 && w[view].y <= 3, "{:?}", w[view]);
        assert!(
            held.values().all(|&k| k != view),
            "{pictures}: the view's cells printed over after Esc"
        );
        assert!(
            w[view + 1..].iter().any(|p| p.x > 51),
            "{pictures}: the preview written again after Esc: {w:?}"
        );
        let (_, after) = written(&shown);
        assert!(after.is_empty(), "{pictures}: nothing left at the end");
    }
}

/// X7-draw2 under a pty, half blocks: `SOPEN_PICTURES=blocks` — the preview's picture is `▀`
/// cells in the right half, nothing written but cells (no kitty command, no sixel, no iTerm2
/// image), and `SOPEN_CELLS`' grid has them; with no `SOPEN_PICTURES` the pty, which answers
/// nothing, gets half blocks too (after the probe's 2 s).
#[test]
fn x7_draw2_half_blocks_in_the_preview_and_with_no_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tp_pictures(tmp.path());
    let cells = tmp.path().join("cells.txt");
    for pictures in ["blocks", ""] {
        let (status, shown) = pictures_run(tmp.path(), &dir, pictures, None);
        assert!(status.success(), "{pictures:?}: {shown:?}");
        assert!(no_kitty(&shown), "{pictures:?}: no kitty command");
        assert!(
            written(&shown).0.is_empty(),
            "{pictures:?}: no sixel, no iTerm2 image"
        );
        let grid = std::fs::read_to_string(&cells).unwrap();
        let rows: Vec<&str> = grid.lines().skip(1).take(30).collect();
        let lit = (rows.iter())
            .filter(|r| r.chars().skip(52).any(|c| c == '▀'))
            .count();
        assert!(
            lit >= 5,
            "{pictures:?}: the preview in half blocks:\n{grid}"
        );
        assert!(
            rows.iter().all(|r| !r.chars().take(50).any(|c| c == '▀')),
            "{pictures:?}: only in the preview side:\n{grid}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// X7-screen (`.prd/10-tui.md` §8 "A remote screen", T12): the screen in force and where it came
// from, read once a run from the process at start (`term::screen::of_process`) and named in F1's
// help. [`isolated`] takes the caller's `SSH_CONNECTION`, `SSH_TTY` and `SOPEN_SCREEN` away, so
// how the gate was started never counts.

/// A pty tall enough that F1's help on the file list shows its last lines — the pictures', the
/// screen's — without scrolling.
const SCREEN_PTY: (u16, u16) = (100, 80);

/// `sopen --tui --here <a folder>` on a [`SCREEN_PTY`] pty, its config file holding `config`,
/// `env` set, F1 pressed once the list is on screen (`help=1`) and the screen written
/// (`SOPEN_CELLS`): the exit status, the stream and the grid, if one was written.
fn screen_run(
    home: &Path,
    config: &str,
    env: Option<(&str, &str)>,
) -> (std::process::ExitStatus, String, Option<String>) {
    let dir = home.join("project");
    if !dir.exists() {
        er_notes(home);
    }
    let path = home.join("screen-config.toml");
    std::fs::write(&path, config).unwrap();
    let cells = home.join("cells.txt");
    let _ = std::fs::remove_file(&cells);
    let mut cmd = sopen_command(home);
    cmd.args(["--tui", "--here"])
        .arg(&dir)
        .env("SOPEN_CONFIG", &path)
        .env("SOPEN_STATE", "help=1")
        .env("SOPEN_CELLS", &cells);
    if let Some((k, v)) = env {
        cmd.env(k, v);
    }
    let what = format!("sopen --tui ({config:?}, {env:?})");
    let (status, shown) = on_a_terminal_of(SCREEN_PTY, cmd, true, &what);
    (status, shown, std::fs::read_to_string(&cells).ok())
}

/// X7-screen under a pty (10 §8, T12): F1's help names the screen the process said, on the line
/// after the pictures' — `SOPEN_SCREEN`; `SSH_TTY` alone in the child's environment; a config
/// holding only `screen`; none of them, local — and names it once.
#[test]
fn x7_screen_f1s_help_names_the_screen_the_process_said() {
    let tmp = tempfile::tempdir().unwrap();
    let cases = [
        (
            "",
            Some(("SOPEN_SCREEN", "remote")),
            "screen: remote (SOPEN_SCREEN)",
        ),
        (
            "",
            Some(("SSH_TTY", "/dev/pts/9")),
            "screen: remote (SSH_TTY)",
        ),
        (
            "screen = \"remote\"\n",
            None,
            "screen: remote (the config's screen)",
        ),
        ("", None, "screen: local (no SSH_CONNECTION, SSH_TTY)"),
    ];
    for (config, env, line) in cases {
        let (status, shown, grid) = screen_run(tmp.path(), config, env);
        assert!(status.success(), "{line}: {shown:?}");
        let grid = grid.unwrap_or_else(|| panic!("{line}: no receipt: {shown:?}"));
        let rows: Vec<&str> = grid.lines().skip(1).take(80).collect();
        let pictures = (rows.iter().position(|r| r.contains("pictures: ")))
            .unwrap_or_else(|| panic!("{line}: the help's last lines on screen:\n{grid}"));
        assert!(rows[pictures + 1].contains(line), "{line}:\n{grid}");
        assert_eq!(grid.matches("screen: ").count(), 1, "{line}:\n{grid}");
    }
}

/// X7-screen under a pty (10 §8): a value the screen does not know — `SOPEN_SCREEN=far`, or the
/// config's `screen = "far"` — ends the run with exit 1 and its error before the terminal is taken
/// (no alternate screen), no receipt written.
#[test]
fn x7_screen_a_wrong_value_is_an_error_before_the_terminal_is_taken() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("screen-config.toml");
    let cases = [
        (
            "",
            Some(("SOPEN_SCREEN", "far")),
            "SOPEN_SCREEN must be local or remote (got 'far')".to_string(),
        ),
        (
            "screen = \"far\"\n",
            None,
            format!("{}: line 1: ", path.display()),
        ),
    ];
    for (config, env, said) in cases {
        let (status, shown, grid) = screen_run(tmp.path(), config, env);
        assert_eq!(status.code(), Some(1), "{said}: {shown:?}");
        assert!(shown.contains(&said), "{said}: {shown:?}");
        assert!(
            !shown.contains("\x1b[?1049h"),
            "{said}: the terminal taken: {shown:?}"
        );
        assert_eq!(grid, None, "{said}");
    }
}

// ---------------------------------------------------------------------------------------------
// X7-video (`.prd/10-tui.md` §8 "Video", T8, T22): a video's view in the terminal, its frame drawn
// by kitty's protocol (`SOPEN_PICTURES=kitty`: the pty answers nothing), played on a local screen
// and shown still on a remote one (`SOPEN_SCREEN`). The local run's clip has no sound track, so
// its playback opens no audio output on the machine the tests run on.

/// A folder `videos` in `home` holding `clip.mkv`: 2 s of 160 × 90 at 30 fps, frame `n` grey
/// `4n` (FFV1, lossless) — with a silent sound track (`sound`) or none. `None` where ffmpeg cannot
/// make it (a failure under `SOPEN_REQUIRE_FFMPEG`).
fn x7_clip(home: &Path, sound: bool) -> Option<PathBuf> {
    let dir = home.join("videos");
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mkv");
    let ffmpeg = std::env::var("SOPEN_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let picture = "color=black:s=160x90:r=30:d=2,format=rgb24,geq=r='4*N':g='4*N':b='4*N'";
    let mut args = vec!["-f", "lavfi", "-i", picture];
    if sound {
        args.extend(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
        args.extend(["-t", "2", "-c:a", "pcm_s16le"]);
    }
    args.extend(["-c:v", "ffv1", "-pix_fmt", "bgr0", clip.to_str().unwrap()]);
    let required = std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some();
    fixture_with(&ffmpeg, &args, "a video clip", required).then_some(dir)
}

/// `sopen --tui --here <videos>` on a pty with `SOPEN_PICTURES=kitty`, `SOPEN_SCREEN=<screen>`,
/// the clip opened (`open=clip.mkv`), `keys` played and its screen written once settled
/// (`SOPEN_CELLS`), `SOPEN_LOG=debug`: the exit status, the stream and the grid.
fn x7_video_run(
    home: &Path,
    dir: &Path,
    screen: &str,
    keys: &str,
) -> (std::process::ExitStatus, String, String) {
    let config = home.join("empty-config.toml");
    std::fs::write(&config, "").unwrap();
    let cells = home.join("cells.txt");
    let _ = std::fs::remove_file(&cells);
    let mut cmd = sopen_command(home);
    cmd.args(["--tui", "--here"])
        .arg(dir)
        .env("SOPEN_CONFIG", &config)
        .env("SOPEN_PICTURES", "kitty")
        .env("SOPEN_SCREEN", screen)
        .env("SOPEN_STATE", "open=clip.mkv")
        .env("SOPEN_KEYS", keys)
        .env("SOPEN_CELLS", &cells)
        .env("SOPEN_LOG", "debug");
    let what = format!("sopen --tui on a video ({screen}, {keys})");
    let (status, shown) = on_a_terminal(cmd, true, &what);
    let grid = std::fs::read_to_string(&cells).unwrap_or_default();
    (status, shown, grid)
}

/// Kitty's images alive at once at most over `g` (a transmit adds its id, a delete of an image
/// takes it, `d=A` all); and whether each frame after the first is sent, placed and only then
/// frees the one before it (`a=t` i, `a=p` i, `a=d,d=I` of the last one, in that order): one
/// image alive between two frames.
fn alive_in(g: &[Graphic]) -> (usize, bool) {
    let acts: Vec<&Graphic> = g.iter().filter(|c| c.get("a").is_some()).collect();
    let mut alive = std::collections::BTreeSet::new();
    let mut most = 0;
    for c in &acts {
        match (c.get("a"), c.get("d")) {
            (Some("t"), _) => {
                alive.insert(c.get("i").unwrap_or("").to_string());
            }
            (Some("d"), Some("I")) => {
                alive.remove(c.get("i").unwrap_or(""));
            }
            (Some("d"), Some("A")) => alive.clear(),
            _ => {}
        }
        most = most.max(alive.len());
    }
    let sent: Vec<usize> = (0..acts.len())
        .filter(|&k| acts[k].get("a") == Some("t"))
        .collect();
    let ordered = sent.windows(2).all(|w| {
        let (last, k) = (acts[w[0]].get("i"), acts[w[1]].get("i"));
        let (place, free) = (acts.get(w[1] + 1), acts.get(w[1] + 2));
        place.is_some_and(|p| p.get("a") == Some("p") && p.get("i") == k)
            && free.is_some_and(|f| f.get("d") == Some("I") && f.get("i") == last)
    });
    (most, ordered)
}

/// X7-video under a pty, a local screen (T8): Shift+L (the loop off) and Space play the clip to
/// its end, then the screen settles and is written — a new image transmitted for each frame (at
/// least 10 distinct in its 2 s, a debug build's rate on a loaded machine among them), each
/// placed inside the view's frame and only then the last one freed — never more than two alive
/// at once, one between two frames — and all deleted before the main screen is back. The view in cells: its transport and `crop and cut` rows, no screen named.
#[test]
fn x7_video_a_local_screen_plays_the_clip_in_kitty() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = x7_clip(tmp.path(), false) else {
        return;
    };
    let (status, shown, grid) = x7_video_run(tmp.path(), &dir, "local", "Shift+L,Space");
    assert!(status.success(), "{shown:?}");
    let g = graphics(&shown);
    let sent: Vec<&Graphic> = g.iter().filter(|g| g.get("a") == Some("t")).collect();
    let ids: std::collections::BTreeSet<&str> = sent.iter().filter_map(|t| t.get("i")).collect();
    assert!(ids.len() >= 10, "{} frames transmitted", ids.len());
    assert!(
        (g.iter())
            .filter(|g| g.get("a") == Some("p"))
            .all(|p| p.at.0 > 2 && p.at.1 == 2),
        "placed inside the view's frame: {g:?}"
    );
    let (most, ordered) = alive_in(&g);
    assert!(
        most <= 2 && ordered,
        "alive at most {most}, ordered {ordered}: {g:?}"
    );
    let leave = shown.rfind("\x1b[?1049l").expect("the terminal left");
    assert!(
        shown[..leave].contains("\x1b_Ga=d,d=A,q=2\x1b\\"),
        "all deleted first"
    );
    assert!(grid.contains("crop and cut: F12 in the window"), "{grid}");
    // Played to its end: the clock where the last frame was shown, its last 2 frame times.
    assert!(
        ["0:01.9", "0:02.00 / 0:02.00"]
            .iter()
            .any(|t| grid.contains(t)),
        "played to its end:\n{grid}"
    );
    assert!(!grid.contains("screen:"), "{grid}");
    assert!(
        shown.contains("playback starts"),
        "the playback's debug line"
    );
}

/// X7-video under a pty, a remote screen (T12, T22): the first frame is transmitted, once, and
/// nothing more — Space starts no playback (no `playback starts` debug line, no `audio off`: no
/// audio output is asked for; the clip has a silent track one would open) and says `F12 plays it
/// in the window` on the view's status row, after the screen's line.
#[test]
fn x7_video_a_remote_screen_shows_one_frame_and_the_f12_line() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = x7_clip(tmp.path(), true) else {
        return;
    };
    let (status, shown, grid) = x7_video_run(tmp.path(), &dir, "remote", "Space");
    assert!(status.success(), "{shown:?}");
    let g = graphics(&shown);
    let sent = g.iter().filter(|g| g.get("a") == Some("t")).count();
    assert_eq!(sent, 1, "the first frame only: {g:?}");
    // No playback, so no audio output asked for (where none can be opened, a playback says
    // `audio off` instead: 1120409 did, once a loop).
    assert!(
        !shown.contains("playback starts") && !shown.contains("audio off"),
        "{shown:?}"
    );
    assert!(
        grid.contains("screen: remote (SOPEN_SCREEN) · F12 plays it in the window · 160×90"),
        "{grid}"
    );
}

/// The built app holds its marker in one piece (`sopen::remote_clients::APP_MARKER`): the B-side
/// client takes it for a real sopen by it, though the app also holds the clients' marker.
#[test]
fn the_app_binary_holds_its_marker() {
    let binary = std::fs::read(env!("CARGO_BIN_EXE_sopen")).unwrap();
    let marker = &sopen::remote_clients::APP_MARKER;
    // The C library's memmem over the raw bytes: the debug binary is hundreds of MB.
    // SAFETY: both pointers and lengths are of live slices; memmem only reads them.
    let found = unsafe {
        libc::memmem(
            binary.as_ptr().cast(),
            binary.len(),
            marker.as_ptr().cast(),
            marker.len(),
        )
    };
    assert!(!found.is_null());
}

/// How many times `needle` is in `hay` (the C library's memmem, match after match).
fn count_in(hay: &[u8], needle: &[u8]) -> usize {
    let mut n = 0;
    let mut at = 0;
    while at < hay.len() {
        // SAFETY: both pointers and lengths are of live slices; memmem only reads them.
        let found = unsafe {
            libc::memmem(
                hay[at..].as_ptr().cast(),
                hay.len() - at,
                needle.as_ptr().cast(),
                needle.len(),
            )
        };
        if found.is_null() {
            break;
        }
        n += 1;
        at = found as usize - hay.as_ptr() as usize + needle.len();
    }
    n
}

/// The app holds the client's marker only inside the clients it embeds — four with
/// `SOPEN_REMOTE_CLIENTS_DIR`, none without — and its own once, as the publish's Package step
/// counts them (preview.yml): a client marker in the app's own code would fail every publish.
#[test]
fn the_app_holds_the_client_marker_only_in_its_clients() {
    let binary = std::fs::read(env!("CARGO_BIN_EXE_sopen")).unwrap();
    let embedded = match option_env!("SOPEN_REMOTE_CLIENTS_DIR") {
        Some(dir) if !dir.is_empty() => 4,
        _ => 0,
    };
    let client = origin_proto::session::client_marker();
    let app = origin_proto::session::app_marker();
    assert_eq!(
        (count_in(&binary, &client), count_in(&binary, &app)),
        (embedded, 1)
    );
}

// ---------------------------------------------------------------------------------------------
// `sopen B` / `sopen ssh B` (`.prd/16-sopen-ssh.md` §2, §3; SS-1, SS-2, SS-5). `ssh` is a stand-in
// that records every call's words (`calls`, each call's words a line each, then `---`) and plays
// the master: `-O check` answers while `master` exists, `-f -N` makes it (and adds a line to
// `logins`), `-O forward -R <B sock>:<A sock>` moves the socket the test bound at `pre.sock` to
// B's path (as sshd makes it there; `FAKE_FORWARD_REFUSE=1`: exit 255 as a server that refuses
// stream-local forwarding), `-O cancel` answers. A subsystem call (`-s`) is this machine's
// OpenSSH `sftp-server`, so B's files are this machine's, under `b/`. A command runs as sshd runs
// it — the words after `--` joined by spaces, `sh -c "<line>"` — with B's home `b/`, B's runtime
// folder `x/`, a PATH of a few tools (and `b/.local/bin`), and a login shell (`login-shell`) that
// answers the probe's `printenv PATH` and, as the session's shell, records its words and the
// session's variables (`session`), says so (`session-started`), holds while `hold` exists and
// exits with `FAKE_SESSION_EXIT`. The install candidates of the probe are pointed elsewhere, so a
// sopen on the test machine is never B's real sopen; the client is the debug build's test file
// (`SOPEN_TEST_REMOTE_CLIENT`).

/// The tools B's commands run besides shell builtins.
const B_TOOLS: [&str; 9] = [
    "sh", "uname", "id", "head", "grep", "tail", "printenv", "cat", "env",
];

/// Where OpenSSH's `sftp-server` may be (`src/remote/sftp.rs`'s list).
const SFTP_SERVERS: [&str; 4] = [
    "/usr/libexec/sftp-server",
    "/usr/lib/openssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
];

/// This machine's `sftp-server`, or `None` (the test skips, unless `SOPEN_REQUIRE_SFTP_SERVER`).
fn sftp_server() -> Option<&'static str> {
    let found = SFTP_SERVERS.into_iter().find(|p| Path::new(p).exists());
    if found.is_none() {
        assert!(
            std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
            "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
        );
        eprintln!("skipping: no sftp-server on this machine");
    }
    found
}

struct OriginSsh {
    dir: PathBuf,
    path: String,
    client: PathBuf,
    /// The socket the stand-in's forward moves to B's path.
    _pre: std::os::unix::net::UnixListener,
}

impl OriginSsh {
    fn new(home: &Path, server: &str) -> Self {
        let dir = home.join("o");
        let bpath = dir.join("bpath");
        for sub in ["b/.local/bin", "bpath"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        // B's runtime folder: private, as the run folder's check wants its parent's child.
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(dir.join("x"))
            .unwrap();
        for tool in B_TOOLS {
            let real = which(tool).unwrap_or_else(|| panic!("{tool} is not on PATH"));
            std::os::unix::fs::symlink(real, bpath.join(tool)).unwrap();
        }
        let unplug: String = [
            "/opt/homebrew/bin/sopen",
            "/usr/local/bin/sopen",
            "/home/linuxbrew/.linuxbrew/bin/sopen",
        ]
        .iter()
        .map(|p| format!(" -e 's|{p}|{}/not-installed{p}|g'", dir.display()))
        .collect();
        let d = dir.display();
        let sleep = which("sleep").unwrap();
        write_stub(
            dir.join("login-shell"),
            format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = -l ] && [ \"$2\" = -c ]; then exec /bin/sh -c \"$3\"; fi\n\
                 {{ printf 'args'; printf ' [%s]' \"$@\"; printf '\\n'; \
                 printf 'sock=%s\\n' \"${{SOPEN_ORIGIN_SOCK-unset}}\"; \
                 printf 'label=%s\\n' \"${{SOPEN_ORIGIN-unset}}\"; \
                 printf 'path=%s\\n' \"${{PATH%%:*}}\"; }} > '{d}/session'\n\
                 : > '{d}/session-started'\n\
                 while [ -e '{d}/hold' ]; do '{sleep}' 0.05; done\n\
                 exit \"${{FAKE_SESSION_EXIT:-0}}\"\n",
                sleep = sleep.display()
            ),
        );
        write_stub(
            dir.join("ssh"),
            format!(
                "#!/bin/sh\n\
                 {{ for a in \"$@\"; do printf '%s\\n' \"$a\"; done; echo ---; }} >> '{d}/calls'\n\
                 if [ \"$1\" = -G ]; then \
                 printf 'controlpath {d}/cm\\nconnecttimeout none\\nrequesttty %s\\n' \"${{FAKE_REQUESTTY:-auto}}\"; \
                 if [ -n \"${{FAKE_REMOTECOMMAND:-}}\" ]; then printf 'remotecommand %s\\n' \"$FAKE_REMOTECOMMAND\"; fi; \
                 exit 0; fi\n\
                 op=; spec=; sub=; prev=\n\
                 for a in \"$@\"; do case $prev in -O) op=$a;; -R) spec=$a;; esac; \
                 if [ \"$a\" = -s ]; then sub=1; fi; prev=$a; done\n\
                 case $op in\n\
                 check) if [ -e '{d}/master' ]; then exit 0; fi; exit 255 ;;\n\
                 forward) if [ -n \"${{FAKE_FORWARD_REFUSE:-}}\" ]; then \
                 echo 'mux_client_forward_request: forwarding request failed' >&2; exit 255; fi; \
                 mv '{d}/pre.sock' \"${{spec%:*}}\"; exit 0 ;;\n\
                 cancel) exit 0 ;;\n\
                 '') ;;\n\
                 *) exit 255 ;;\n\
                 esac\n\
                 case \" $* \" in *' -f -N '*) : > '{d}/master'; echo login >> '{d}/logins'; exit 0 ;; esac\n\
                 if [ -n \"$sub\" ]; then exec '{server}'; fi\n\
                 while [ \"$#\" -gt 0 ] && [ \"$1\" != -- ]; do shift; done\n\
                 shift\n\
                 line=$(printf '%s' \"$*\" | sed{unplug})\n\
                 case $line in *sopen-probe*) if [ -n \"${{FAKE_PROBE_FLOOD:-}}\" ]; then exec '{yes}'; fi;; esac\n\
                 HOME='{d}/b' XDG_RUNTIME_DIR='{d}/x' SHELL='{d}/login-shell' \
                 PATH='{d}/b/.local/bin:{bpath}' exec /bin/sh -c \"$line\"\n",
                bpath = bpath.display(),
                yes = which("yes").unwrap().display()
            ),
        );
        let client = dir.join("client");
        std::fs::write(&client, b"\x7fELF the test's client").unwrap();
        let pre = std::os::unix::net::UnixListener::bind(dir.join("pre.sock")).unwrap();
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        Self {
            dir,
            path,
            client,
            _pre: pre,
        }
    }

    /// `sopen <args>` as the owner runs it, the stand-in first on PATH.
    fn command(&self, home: &Path, args: &[&str]) -> Command {
        let mut cmd = sopen_command(home);
        cmd.args(args)
            .env("PATH", &self.path)
            .env("HOME", home.join("a-home"))
            .env("SOPEN_TEST_REMOTE_CLIENT", &self.client);
        cmd
    }

    /// Every call's words.
    fn calls(&self) -> Vec<Vec<String>> {
        let text = std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default();
        text.split("---\n")
            .filter(|c| !c.is_empty())
            .map(|c| c.lines().map(str::to_string).collect())
            .collect()
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    fn cm(&self) -> String {
        self.dir.join("cm").display().to_string()
    }

    /// The `-O <op>` calls, in order.
    fn ops(&self) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|c| c.iter().any(|w| w == "-O"))
            .collect()
    }

    /// The forward's spec (`-R`'s word): B's socket, then A's.
    fn forward(&self) -> Option<(String, String)> {
        let call = self
            .ops()
            .into_iter()
            .find(|c| c.contains(&"forward".into()))?;
        let spec = call[call.iter().position(|w| w == "-R")? + 1].clone();
        let (b, a) = spec.rsplit_once(':')?;
        Some((b.to_string(), a.to_string()))
    }

    /// Waits for the session's shell to be running (a ceiling only).
    fn wait_session(&self) {
        let until = std::time::Instant::now() + HANG_GUARD;
        while !self.dir.join("session-started").exists() {
            assert!(
                std::time::Instant::now() < until,
                "the session did not start"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

/// The master's options as `connection_args` gives them for the stand-in's control path.
fn master_args(cm: &str) -> Vec<String> {
    let mut args = vec!["-S".to_string(), cm.to_string()];
    for opt in [
        "ControlMaster=auto",
        "ControlPersist=60s",
        "ServerAliveInterval=10",
        "ServerAliveCountMax=3",
        "ConnectTimeout=15",
    ] {
        args.extend(["-o".to_string(), opt.to_string()]);
    }
    args
}

/// SS-1: every step's exact words — `ssh -G`, the master (the one login), the session's SFTP,
/// the probe, the forward on the master, the session with BOOT — and the end: `-O check`, `-O
/// cancel`, B's socket removed over SFTP, A's listener gone; the session's code is sopen's.
#[test]
fn ss1_every_step_on_the_master_and_the_end() {
    let Some(server) = sftp_server() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let out = finished(
        {
            let mut cmd = ssh.command(tmp.path(), &["ssh", "box"]);
            cmd.env("FAKE_SESSION_EXIT", "7");
            cmd
        },
        "sopen ssh box",
    );
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(7), "{stderr}");
    let cm = ssh.cm();
    let calls = ssh.calls();
    let state = tmp.path().join("state");
    assert_eq!(
        calls[0],
        ["-G", "-S", &format!("{}/cm-%C", state.display()), "box"]
    );
    assert_eq!(calls[1], ["-S", &cm, "-O", "check", "box"]);
    let mut start = master_args(&cm);
    start.extend(["-f", "-N", "box"].map(String::from));
    assert_eq!(calls[2], start, "the master: the one login");
    assert_eq!(ssh.file("logins").lines().count(), 1);
    assert_eq!(
        calls[3],
        [
            "-S",
            &cm,
            "-o",
            "BatchMode=yes",
            "-T",
            "-p",
            "9",
            "-s",
            "none",
            "--",
            "sftp"
        ]
    );
    // The probe: on the master, no terminal, no input.
    let mut probe = master_args(&cm);
    probe.extend(
        [
            "-T",
            "-n",
            "-o",
            "RemoteCommand=none",
            "-o",
            "LogLevel=ERROR",
            "box",
            "--",
            "exec",
            "'sh'",
            "'-c'",
        ]
        .map(String::from),
    );
    assert_eq!(calls[4][..probe.len()], probe[..]);
    assert_eq!(calls[4].last().unwrap(), "'sopen-probe'");
    // The forward: B's socket in B's runtime folder, A's in A's state folder.
    let (b_sock, a_sock) = ssh.forward().expect("a forward");
    let run = ssh.dir.join("x/sopen");
    assert!(
        b_sock.starts_with(&format!("{}/", run.display())),
        "{b_sock}"
    );
    let name = b_sock.rsplit('/').next().unwrap();
    assert!(
        name.len() == 21
            && name.ends_with(".sock")
            && name[..16].bytes().all(|b| b.is_ascii_hexdigit()),
        "{name}"
    );
    assert_eq!(a_sock, format!("{}/rev-{}", state.display(), name));
    let spec = format!("{b_sock}:{a_sock}");
    assert_eq!(calls[5], ["-S", &cm, "-O", "forward", "-R", &spec, "box"]);
    // The session.
    let session = &calls[6];
    let mut head = master_args(&cm);
    head.extend(
        [
            "-T",
            "-o",
            "RemoteCommand=none",
            "box",
            "--",
            "exec",
            "'sh'",
            "'-c'",
        ]
        .map(String::from),
    );
    assert_eq!(session[..head.len()], head[..], "{session:?}");
    let client_dir = ssh.dir.join("b/.local/share/sopen/remote");
    let words = &session[head.len() + 1..];
    assert_eq!(words[0], "'sopen-ssh'");
    assert_eq!(words[1], format!("'{b_sock}'"));
    assert!(
        words[3].starts_with(&format!("'{}/", client_dir.display())),
        "{words:?}"
    );
    assert_eq!(words[4], "''");
    // The end.
    assert_eq!(calls[7], ["-S", &cm, "-O", "check", "box"]);
    assert_eq!(calls[8], ["-S", &cm, "-O", "cancel", "-R", &spec, "box"]);
    assert_eq!(calls.len(), 9, "{calls:?}");
    assert!(!Path::new(&b_sock).exists(), "B's socket removed");
    assert!(!Path::new(&a_sock).exists(), "A's listener gone");
    // What the session's shell had: the socket, the label, the client first on PATH.
    let rec = ssh.file("session");
    assert!(rec.contains("args [-l]\n"), "{rec}");
    assert!(rec.contains(&format!("sock={b_sock}\n")), "{rec}");
    assert!(!rec.contains("label=unset"), "{rec}");
    let installed = std::fs::read_dir(&client_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .find(|n| n.len() == 12)
        .unwrap();
    let dir = client_dir.join(&installed);
    assert!(rec.contains(&format!("path={}\n", dir.display())), "{rec}");
    assert_eq!(
        std::fs::read(dir.join("sopen")).unwrap(),
        std::fs::read(&ssh.client).unwrap()
    );
    // `~/.local/bin` is on B's login PATH and B has no real sopen: the launcher there too.
    assert!(ssh.dir.join("b/.local/bin/sopen").exists());
    assert!(
        stderr.contains(&format!(
            "from a shell started before this session: {}/sopen --target origin FILE",
            dir.display()
        )),
        "{stderr}"
    );
}

/// SS-1: the end on SIGTERM and SIGHUP — `-O check`, `-O cancel`, B's socket removed, A's
/// listener gone — and 128 + the signal; with the master gone by then, no step is taken and no
/// login is started.
#[test]
fn ss1_the_end_on_a_signal_and_with_the_master_gone() {
    let Some(server) = sftp_server() else { return };
    for (signal, master_gone) in [
        (libc::SIGTERM, false),
        (libc::SIGHUP, false),
        (libc::SIGTERM, true),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = OriginSsh::new(tmp.path(), server);
        std::fs::write(ssh.dir.join("hold"), b"").unwrap();
        let mut cmd = ssh.command(tmp.path(), &["ssh", "box"]);
        // SIGHUP at its default too (a runner started under `nohup` ignores it).
        default_signals(&mut cmd, &[libc::SIGHUP]);
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let mut guard = Reaped(Some(cmd.spawn().unwrap()));
        ssh.wait_session();
        let (b_sock, a_sock) = ssh.forward().unwrap();
        assert!(Path::new(&b_sock).exists() && Path::new(&a_sock).exists());
        if master_gone {
            std::fs::remove_file(ssh.dir.join("master")).unwrap();
        }
        let child = guard.0.as_mut().unwrap();
        // SAFETY: a plain kill(2) on our child.
        unsafe { libc::kill(child.id() as libc::pid_t, signal) };
        let status = {
            let until = std::time::Instant::now() + HANG_GUARD;
            loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break status;
                }
                assert!(std::time::Instant::now() < until, "sopen did not end");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        guard.0 = None;
        assert_eq!(status.code(), Some(128 + signal), "{signal}");
        let ops = ssh.ops();
        let last = ops.last().unwrap();
        assert!(!Path::new(&a_sock).exists(), "A's listener gone");
        assert_eq!(ssh.file("logins").lines().count(), 1, "no new login");
        if master_gone {
            assert_eq!(last, &["-S", &ssh.cm(), "-O", "check", "box"], "{ops:?}");
            assert!(
                Path::new(&b_sock).exists(),
                "nothing reaches B without the master"
            );
        } else {
            assert_eq!(last[..4], ["-S", &ssh.cm(), "-O", "cancel"], "{ops:?}");
            assert!(!Path::new(&b_sock).exists(), "B's socket removed");
        }
        let _ = std::fs::remove_file(ssh.dir.join("hold"));
    }
}

/// SS-1: B refusing stream-local forwarding is one warning line and a plain session — no
/// socket, nothing to cancel.
#[test]
fn ss1_a_refused_forward_is_one_warning_and_a_plain_session() {
    let Some(server) = sftp_server() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let mut cmd = ssh.command(tmp.path(), &["ssh", "box"]);
    cmd.env("FAKE_FORWARD_REFUSE", "1");
    let out = finished(cmd, "sopen ssh box");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    // One line, every line of stderr counted: ssh's own words are in it, not beside it.
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    assert!(lines[0].starts_with("sopen: "), "{stderr}");
    assert!(lines[0].contains("a plain session"), "{stderr}");
    assert!(
        lines[0].contains("mux_client_forward_request: forwarding request failed"),
        "{stderr}"
    );
    let rec = ssh.file("session");
    assert!(rec.contains("sock=unset\n"), "{rec}");
    assert!(!ssh.ops().iter().any(|c| c.contains(&"cancel".into())));
    let state = tmp.path().join("state");
    assert!(!std::fs::read_dir(&state).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with("rev-")));
}

/// SS-1: a command runs through B's shell (`$SHELL -c`), no terminal; ssh options are refused
/// with 16 §2's sentence and nothing runs; SS-5: `RequestTTY force` with no terminal here is
/// `-tt`, and a configured `RemoteCommand` is the command.
#[test]
fn ss1_a_command_options_refused_and_request_tty() {
    let Some(server) = sftp_server() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let out = finished(
        ssh.command(tmp.path(), &["ssh", "box", "ls", "-l", "a b"]),
        "cmd",
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(ssh.file("session").contains("args [-c] [ls -l a b]\n"));
    let session = ssh
        .calls()
        .into_iter()
        .find(|c| c.contains(&"'sopen-ssh'".into()))
        .unwrap();
    assert!(session.contains(&"-T".to_string()) && session.contains(&"'ls -l a b'".to_string()));

    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let out = finished(ssh.command(tmp.path(), &["ssh", "-p", "22", "box"]), "-p");
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        text(&out.stderr).trim_end(),
        "sopen: ssh: '-p' starts with '-' — ports, users, jump hosts and other options live in \
         ~/.ssh/config under the alias"
    );
    assert!(ssh.calls().is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let mut cmd = ssh.command(tmp.path(), &["ssh", "box"]);
    cmd.env("FAKE_REQUESTTY", "force")
        .env("FAKE_REMOTECOMMAND", "tmux new -A");
    let out = finished(cmd, "force");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let session = ssh
        .calls()
        .into_iter()
        .find(|c| c.contains(&"'sopen-ssh'".into()))
        .unwrap();
    assert!(session.contains(&"-tt".to_string()), "{session:?}");
    assert!(ssh.file("session").contains("args [-c] [tmux new -A]\n"));
}

/// SS-2: `sopen box` with `Host box` in `~/.ssh/config` and nothing at `./box` is the login;
/// `./box` there is the folder; a name that is no alias keeps today's meaning, no ssh.
#[test]
fn ss2_sopen_b_routes_by_the_ssh_config_and_dot_b() {
    let Some(server) = sftp_server() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let ssh_dir = tmp.path().join("a-home/.ssh");
    std::fs::create_dir_all(&ssh_dir).unwrap();
    std::fs::write(ssh_dir.join("config"), "Host box\n  User me\n").unwrap();
    let cwd = tmp.path().join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut cmd = ssh.command(tmp.path(), &["box"]);
    cmd.current_dir(&cwd);
    let out = finished(cmd, "sopen box");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(ssh.calls()[0][0], "-G");
    assert!(ssh.dir.join("session-started").exists(), "the login");

    std::fs::remove_file(ssh.dir.join("calls")).unwrap();
    std::fs::create_dir(cwd.join("box")).unwrap();
    std::fs::write(cwd.join("box/inside.txt"), b"x").unwrap();
    let mut cmd = ssh.command(tmp.path(), &["box"]);
    cmd.current_dir(&cwd).env("SOPEN_LIST", "1");
    let out = finished(cmd, "sopen ./box");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("inside"),
        "{}",
        text(&out.stdout)
    );
    assert!(ssh.calls().is_empty(), "the folder, no ssh");

    let mut cmd = ssh.command(tmp.path(), &["nothere"]);
    cmd.current_dir(&cwd);
    let out = finished(cmd, "sopen nothere");
    assert_eq!(out.status.code(), Some(1));
    assert!(ssh.calls().is_empty(), "not an alias: no ssh");
}

/// A private sshd on a free loopback port (16 §8 SS-4's master-only receipt): this machine's
/// `sshd` as this user, a throwaway host key and user key, never the system's sshd; its log
/// (`-e`, VERBOSE) says every connection and authentication. Killed when this goes.
struct PrivateSshd {
    dir: tempfile::TempDir,
    pid: Option<u32>,
    /// `ssh` that reads `ssh_config` here (`-F`), first on PATH.
    path: String,
}

impl PrivateSshd {
    /// `None` (a skip, said) without sshd, ssh-keygen or sftp-server, or when it does not start
    /// — unless `SOPEN_REQUIRE_SSHD` is set.
    fn start() -> Option<Self> {
        Self::start_with("")
    }

    /// [`PrivateSshd::start`], `served` the arguments of its `sftp-server`.
    fn start_with(served: &str) -> Option<Self> {
        let required = std::env::var_os("SOPEN_REQUIRE_SSHD").is_some();
        let skip = |why: &str| {
            assert!(!required, "SOPEN_REQUIRE_SSHD is set but {why}");
            eprintln!("skipping: {why}");
            None
        };
        let sshd = ["/usr/sbin/sshd", "/usr/local/sbin/sshd"]
            .into_iter()
            .find(|p| Path::new(p).exists());
        let (Some(sshd), Some(keygen), Some(ssh), Some(server)) =
            (sshd, which("ssh-keygen"), which("ssh"), sftp_server())
        else {
            return skip("no sshd, ssh-keygen, ssh or sftp-server");
        };
        // Short: ssh's control socket path must fit 104 bytes.
        let dir = tempfile::Builder::new()
            .prefix("so")
            .tempdir_in("/tmp")
            .unwrap();
        let d = dir.path().display().to_string();
        for key in ["hostkey", "userkey"] {
            let ok = Command::new(&keygen)
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(dir.path().join(key))
                .status()
                .unwrap();
            assert!(ok.success());
        }
        std::fs::copy(
            dir.path().join("userkey.pub"),
            dir.path().join("authorized_keys"),
        )
        .unwrap();
        let mut attempts = 0;
        let mut child = 'attempt: loop {
            attempts += 1;
            let attempt = attempts;
            let port = std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port();
            std::fs::write(
                dir.path().join("sshd_config"),
                format!(
                    "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/hostkey\n\
                     AuthorizedKeysFile {d}/authorized_keys\nPidFile {d}/sshd.pid\nStrictModes no\n\
                     UsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\
                     PubkeyAuthentication yes\nSubsystem sftp {server} {served}\nLogLevel VERBOSE\n"
                ),
            )
            .unwrap();
            let user = text(&Command::new("id").arg("-un").output().unwrap().stdout)
                .trim()
                .to_string();
            let host = |name: &str, extra: &str| {
                format!(
                    "Host {name}\n  HostName 127.0.0.1\n  Port {port}\n  User {user}\n{extra}\
                     IdentityFile {d}/userkey\n  IdentitiesOnly yes\n  UserKnownHostsFile {d}/known\n\
                     StrictHostKeyChecking no\n  BatchMode yes\n"
                )
            };
            std::fs::write(
                dir.path().join("ssh_config"),
                format!(
                    "{}{}",
                    host("jump", "  "),
                    // A `RemoteCommand` as the owner's tmux attach is: ssh refuses it beside a
                    // subsystem or a command, so every master-only ssh must say `none`.
                    host(
                        "b",
                        "  ProxyJump jump\n  RemoteCommand echo remote-command-ran\n  "
                    )
                ),
            )
            .unwrap();
            let log = std::fs::File::create(dir.path().join("sshd.log")).unwrap();
            let mut child = Command::new(sshd)
                .args(["-D", "-e", "-f"])
                .arg(dir.path().join("sshd_config"))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(log)
                .spawn()
                .unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            // Its own listener, said in its log: a port another program took meanwhile (the bind
            // above lets it go before sshd binds it) answers the connect while sshd has failed —
            // then another port.
            let listening = format!("Server listening on 127.0.0.1 port {port}.");
            let said = || std::fs::read_to_string(dir.path().join("sshd.log")).unwrap_or_default();
            while !said().contains(&listening)
                || std::net::TcpStream::connect(("127.0.0.1", port)).is_err()
            {
                if child.try_wait().unwrap().is_some() || std::time::Instant::now() > until {
                    let _ = child.kill();
                    let _ = child.wait();
                    if attempt < 5 && said().contains("Address already in use") {
                        continue 'attempt;
                    }
                    return skip(&format!("sshd did not start as this user: {}", said()));
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            break child;
        };
        let pid = child.id();
        // That probe connection is in the log too: what counts is what comes after it.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        write_stub(
            dir.path().join("ssh"),
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{d}/ssh-calls'\nexec '{}' -F '{d}/ssh_config' \"$@\"\n",
                ssh.display()
            ),
        );
        let path = format!("{d}:{}", std::env::var("PATH").unwrap_or_default());
        Some(Self {
            dir,
            pid: Some(pid),
            path,
        })
    }

    /// Connections and authentications sshd has logged so far.
    fn seen(&self) -> (usize, usize) {
        let log = std::fs::read_to_string(self.dir.path().join("sshd.log")).unwrap();
        (
            log.matches("Connection from").count(),
            log.matches("Accepted publickey").count(),
        )
    }

    /// Waits until sshd's log has said `n` connections at least (a ceiling only).
    fn wait_connections(&self, n: usize) {
        let until = std::time::Instant::now() + HANG_GUARD;
        while self.seen().0 < n {
            assert!(std::time::Instant::now() < until, "sshd: {:?}", self.seen());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn ssh(&self) -> Command {
        let mut cmd = Command::new(self.dir.path().join("ssh"));
        cmd.stdin(std::process::Stdio::null());
        cmd
    }

    fn control(&self) -> PathBuf {
        self.dir.path().join("ctl")
    }

    /// The processes whose command line names this fixture's folder: its ssh, its sshd.
    fn left(&self) -> Vec<libc::pid_t> {
        let folder = format!("{}/", self.dir.path().display());
        let found = Command::new("pgrep").args(["-f", &folder]).output();
        let found = found.map(|out| text(&out.stdout)).unwrap_or_default();
        found.lines().filter_map(|pid| pid.parse().ok()).collect()
    }
}

impl Drop for PrivateSshd {
    fn drop(&mut self) {
        let _ = self
            .ssh()
            .arg("-S")
            .arg(self.control())
            .args(["-O", "exit", "b"])
            .stderr(std::process::Stdio::null())
            .status();
        if let Some(pid) = self.pid.take() {
            // SAFETY: a plain kill(2) on the sshd this test started.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
        // Every ssh that names this folder's config, as each of the test's does: one that found
        // another master at its path keeps a connection of its own, and the sshd's child at its
        // other end lives on as well (F-cli-ssh-leak).
        for pid in self.left() {
            // SAFETY: a plain kill(2) on an ssh of this test's own folder.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
}

/// SS-4, master-only (16 §6), against a real sshd: with the session's master up, a
/// `--from-origin` child reads B's folder through it — an alias that reaches B by `ProxyJump`
/// and has a `RemoteCommand` — and sshd sees no new connection; with the master gone (key authentication still there), the
/// child fails as `the session to b has ended` and sshd sees nothing at all, and an ssh with the
/// master-only options fails without connecting — where the same ssh without them does connect.
#[test]
fn ss4_master_only_never_connects_afresh() {
    let Some(sshd) = PrivateSshd::start() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("on-b");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("from-b.txt"), b"x").unwrap();
    sshd.wait_connections(1);
    let ctl = sshd.control();
    let master = sshd
        .ssh()
        .arg("-S")
        .arg(&ctl)
        .args([
            "-o",
            "ControlMaster=yes",
            "-o",
            "ControlPersist=120",
            "-f",
            "-N",
            "b",
        ])
        .status()
        .unwrap();
    if !master.success() {
        // A machine whose sshd runs but will not let this user in (a CI runner's): no receipt.
        assert!(
            std::env::var_os("SOPEN_REQUIRE_SSHD").is_none(),
            "SOPEN_REQUIRE_SSHD is set but the private sshd refused the login"
        );
        eprintln!("skipping: the private sshd refused the login");
        return;
    }
    // The probe, the jump host and B: three connections, two authentications.
    sshd.wait_connections(3);
    let before = sshd.seen();
    let child = |home: &Path| {
        let mut cmd = sopen_command(home);
        cmd.args(["--here", "--from-origin", "b", "--"])
            .arg(format!("b:{}", folder.display()))
            .env("PATH", &sshd.path)
            .env("SOPEN_ORIGIN_CONTROL", &ctl)
            .env("SOPEN_LIST", "1")
            .env("DISPLAY", ":99");
        finished(cmd, "sopen --from-origin b")
    };
    let out = child(tmp.path());
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("from-b"),
        "{}",
        text(&out.stdout)
    );
    assert_eq!(sshd.seen(), before, "through the master, nothing new");
    let calls = std::fs::read_to_string(sshd.dir.path().join("ssh-calls")).unwrap();
    assert!(
        calls
            .contains("-o ControlMaster=no -o ProxyCommand=false -o BatchMode=yes -o RemoteCommand=none -T -s b -- sftp"),
        "{calls}"
    );
    assert!(!calls.contains("-p 9"), "never the crate's ssh: {calls}");
    // Text from B never leaves sopen: a run the hooks keep without xtools would hand it to an
    // editor, which a `--from-origin` run refuses (without hooks it is xtools's editor).
    let mut cmd = sopen_command(tmp.path());
    cmd.args(["--here", "--from-origin", "b", "--"])
        .arg(format!("b:{}/from-b.txt", folder.display()))
        .env("PATH", &sshd.path)
        .env("SOPEN_ORIGIN_CONTROL", &ctl)
        .env("SOPEN_LIST", "1")
        .env("DISPLAY", ":99");
    let out = finished(cmd, "text from b");
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr)
            .contains("an editor outside sopen is not offered for a file opened from b"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(sshd.seen(), before);
    // The master goes; key authentication is still there.
    let exit = sshd
        .ssh()
        .arg("-S")
        .arg(&ctl)
        .args(["-O", "exit", "b"])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(exit.success());
    let out = child(tmp.path());
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("the session to b has ended"),
        "{}",
        text(&out.stderr)
    );
    // The master-only ssh itself, the master gone: it fails, never connecting (the `false`
    // proxy wins over `ProxyJump`).
    let only = sshd
        .ssh()
        .arg("-S")
        .arg(&ctl)
        .args(sopen::remote::MASTER_ONLY_OPTIONS)
        .args(["-T", "-s", "b", "--", "sftp"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert_eq!(only.code(), Some(255));
    assert_eq!(sshd.seen(), before, "no connection, no authentication");
    // The counter can see one: the same ssh without the options logs in afresh.
    let afresh = sshd
        .ssh()
        .arg("-S")
        .arg(&ctl)
        .args(["-o", "ControlMaster=no", "-o", "RemoteCommand=none"])
        .args(["-T", "b", "--", "true"])
        .status()
        .unwrap();
    assert!(afresh.success());
    assert!(sshd.seen().1 > before.1);
}

/// A page server on "B" (this machine's loopback, behind the private sshd): it logs every
/// connection it accepts; `/hold` is read and never answered, its connection waited on until it
/// ends (`eof` logged); anything else gets `page-from-b <path>` and the connection closed.
struct PageOnB {
    port: u16,
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl PageOnB {
    fn start() -> Self {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let theirs = log.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                theirs.lock().unwrap().push("accepted".into());
                let log = theirs.clone();
                std::thread::spawn(move || {
                    let mut head = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => {
                                log.lock().unwrap().push("eof".into());
                                return;
                            }
                            Ok(n) => head.extend_from_slice(&buf[..n]),
                        }
                    }
                    let first = String::from_utf8_lossy(&head)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    log.lock().unwrap().push(first.clone());
                    let path = first.split(' ').nth(1).unwrap_or("").to_string();
                    if path.starts_with("/hold") {
                        let ended = loop {
                            match stream.read(&mut buf) {
                                Ok(0) => break "eof",
                                Ok(_) => continue,
                                Err(_) => break "error",
                            }
                        };
                        log.lock().unwrap().push(format!("{ended} {path}"));
                        // `/hold-mute`: a server that keeps a half-closed connection open and
                        // never writes — held until the test lets it go.
                        if path.starts_with("/hold-mute") {
                            std::thread::sleep(std::time::Duration::from_secs(45));
                        }
                        return;
                    }
                    if path.starts_with("/big") {
                        // A body without end, written until the reader stops taking it.
                        let _ = write!(stream, "HTTP/1.0 200 OK\r\n\r\n");
                        let chunk = vec![b'x'; 64 * 1024];
                        while stream.write_all(&chunk).is_ok() {}
                        log.lock().unwrap().push(format!("ended {path}"));
                        return;
                    }
                    let body = format!("page-from-b {path}");
                    let _ = write!(
                        stream,
                        "HTTP/1.0 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        PageOnB { port, log }
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// Waits until the log holds `line` (a ceiling only).
    fn wait_for(&self, line: &str) {
        let until = std::time::Instant::now() + HANG_GUARD;
        while !self.log().iter().any(|l| l == line) {
            assert!(
                std::time::Instant::now() < until,
                "{line}: {:?}",
                self.log()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// `GET <path>` through the tunnel at `port`: everything that came back before the close.
fn through(port: u16, path: &str) -> String {
    use std::io::{Read as _, Write as _};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(HANG_GUARD)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n"
    )
    .unwrap();
    let mut back = Vec::new();
    let _ = stream.read_to_end(&mut back);
    text(&back)
}

/// The address child of a `sopen B` session in its windowless test form
/// (`SOPEN_TEST_TUNNEL_ONLY=1`, a debug build's): started for `address`, its ssh — the private
/// sshd's, each run recording its pid in `pids` — and the session's master.
struct AddressChild {
    child: Reaped,
    out: std::io::BufReader<std::process::ChildStdout>,
    port: u16,
}

impl AddressChild {
    fn start(sshd: &PrivateSshd, home: &Path, address: &str) -> Self {
        use std::io::BufRead as _;
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        write_stub(
            bin.join("ssh"),
            format!(
                "#!/bin/sh\necho $$ $(ps -o pgid= -p $$ | tr -d ' ') >> '{}/pids'\n\
                 exec '{}/ssh' \"$@\"\n",
                home.display(),
                sshd.dir.path().display()
            ),
        );
        let mut cmd = sopen_command(home);
        cmd.args(["--here", "--from-origin", "b", "--address"])
            .env("PATH", format!("{}:{}", bin.display(), sshd.path))
            .env("SOPEN_ORIGIN_CONTROL", sshd.control())
            .env("SOPEN_TEST_TUNNEL_ONLY", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit());
        let mut child = Reaped(Some(cmd.spawn().unwrap()));
        // The session's pipe, as `sopen B`'s handler writes it: the address, then held.
        let stdin = child.0.as_mut().unwrap().stdin.as_mut().unwrap();
        std::io::Write::write_all(stdin, format!("{address}\n").as_bytes()).unwrap();
        let mut out = std::io::BufReader::new(child.0.as_mut().unwrap().stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let port = line
            .trim_end()
            .strip_prefix("sopen-test-tunnel ")
            .unwrap_or_else(|| panic!("{line}"))
            .parse()
            .unwrap();
        AddressChild { child, out, port }
    }

    /// What the relays said last.
    fn said(&mut self) -> String {
        use std::io::{BufRead as _, Write as _};
        let stdin = self.child.0.as_mut().unwrap().stdin.as_mut().unwrap();
        stdin.write_all(b"said\n").unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        line.trim_end()
            .strip_prefix("sopen-test-tunnel-said ")
            .unwrap_or_else(|| panic!("{line}"))
            .to_string()
    }

    /// What the relays said once a relay that failed has ended (its ssh's words are read
    /// after the connection is closed): the first word other than `none` (a ceiling only).
    fn said_failure(&mut self) -> String {
        let until = std::time::Instant::now() + HANG_GUARD;
        loop {
            let said = self.said();
            if said != "none" || std::time::Instant::now() > until {
                return said;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// The window's close (`close` on its input): its last line and its exit.
    fn close(mut self) -> (String, std::process::ExitStatus) {
        use std::io::{Read as _, Write as _};
        let stdin = self.child.0.as_mut().unwrap().stdin.as_mut().unwrap();
        stdin.write_all(b"close\n").unwrap();
        let mut rest = String::new();
        let _ = self.out.read_to_string(&mut rest);
        let status = ended(&mut self.child);
        (rest, status)
    }

    /// `sopen B` gone: the session's pipe ends; what the tunnel said then.
    fn end_session(&mut self) -> String {
        use std::io::BufRead as _;
        drop(self.child.0.as_mut().unwrap().stdin.take());
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        line.trim_end()
            .strip_prefix("sopen-test-tunnel-ended ")
            .unwrap_or_else(|| panic!("{line}"))
            .to_string()
    }

    /// Still running (its window stays after the session's end).
    fn running(&mut self) -> bool {
        self.child.0.as_mut().unwrap().try_wait().unwrap().is_none()
    }
}

/// The relays' ssh processes the stand-in ssh recorded under `home` (one at least) and their
/// guards' process groups (the guard, its watcher and its `sleep`): all ended (a ceiling only).
fn relays_gone(home: &Path) {
    let pids = std::fs::read_to_string(home.join("pids")).unwrap_or_default();
    assert!(pids.lines().count() > 0, "no relay's ssh was recorded");
    let until = std::time::Instant::now() + HANG_GUARD;
    for line in pids.lines() {
        let mut ids = line
            .split_whitespace()
            .filter_map(|p| p.parse::<i32>().ok());
        let (Some(pid), group) = (ids.next(), ids.next()) else {
            continue;
        };
        // SAFETY: kill(2) with signal 0 only asks whether a process (a group) is there.
        let there = || unsafe {
            libc::kill(pid, 0) == 0 || group.is_some_and(|g| g > 1 && libc::kill(-g, 0) == 0)
        };
        while there() {
            assert!(
                std::time::Instant::now() < until,
                "the relay's ssh {pid} or its guard's group {group:?} is still there"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// The session's master, started on the private sshd as `sopen B`'s is: `None` (a skip, said)
/// where sshd will not let this user in and `SOPEN_REQUIRE_SSHD` is unset.
fn master(sshd: &PrivateSshd) -> Option<()> {
    sshd.wait_connections(1);
    let up = sshd
        .ssh()
        .arg("-S")
        .arg(sshd.control())
        .args([
            "-o",
            "ControlMaster=yes",
            "-o",
            "ControlPersist=120",
            "-f",
            "-N",
            "b",
        ])
        .status()
        .unwrap();
    if !up.success() {
        assert!(
            std::env::var_os("SOPEN_REQUIRE_SSHD").is_none(),
            "SOPEN_REQUIRE_SSHD is set but the private sshd refused the login"
        );
        eprintln!("skipping: the private sshd refused the login");
        return None;
    }
    sshd.wait_connections(3);
    Some(())
}

/// M40-url (16 §6.1), against a real sshd: an address child's tunnel relays a page from a
/// loopback server behind the sshd through the session's master — `-W` with the master-only
/// options, no new connection or login — on the next port when B's own is taken here (the page's
/// server is on this machine); the window's close (the input's end) ends every relay's ssh and
/// the listener, and the page's server sees its held connection end.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "SOPEN_TEST_TUNNEL_ONLY is read by a debug build only: a release build would open the window"
)]
fn m40_url_the_tunnel_relays_through_the_master_and_dies_with_the_window() {
    let Some(sshd) = PrivateSshd::start() else {
        return;
    };
    if master(&sshd).is_none() {
        return;
    }
    let before = sshd.seen();
    let page = PageOnB::start();
    let tmp = tempfile::tempdir().unwrap();
    let mut child = AddressChild::start(
        &sshd,
        tmp.path(),
        &format!("http://127.0.0.1:{}/app?x=1", page.port),
    );
    // Never B's port: a random dynamic one.
    assert_ne!(child.port, page.port);
    assert!(child.port >= 49152, "{}", child.port);
    let back = through(child.port, "/app?x=1");
    assert!(back.contains("page-from-b /app?x=1"), "{back}");
    assert_eq!(child.said(), "none");
    assert_eq!(
        sshd.seen(),
        before,
        "through the master: no connection, no login"
    );
    let calls = std::fs::read_to_string(sshd.dir.path().join("ssh-calls")).unwrap();
    assert!(
        calls.contains(&format!(
            "-o ControlMaster=no -o ProxyCommand=false -o BatchMode=yes -o RemoteCommand=none \
             -W 127.0.0.1:{} b",
            page.port
        )),
        "{calls}"
    );
    // A connection held open, as a page's keep-alive or WebSocket: the close ends it on B too.
    let port = child.port;
    let mut held = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    std::io::Write::write_all(&mut held, b"GET /hold HTTP/1.0\r\n\r\n").unwrap();
    page.wait_for("GET /hold HTTP/1.0");
    let (rest, status) = child.close();
    assert!(status.success(), "{status:?} {rest}");
    assert!(rest.contains("sopen-test-tunnel-closed"), "{rest}");
    page.wait_for("eof /hold");
    relays_gone(tmp.path());
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
        "the listener is gone"
    );
    assert_eq!(sshd.seen(), before);
}

/// A port nothing listens on behind B at 127.0.0.1 (held on `::1` by `v6`): B's sshd refuses the
/// forwarding, and the tunnel says so; the port is not taken over here.
fn refused_forwarding(sshd: &PrivateSshd, v6: &std::net::TcpListener) {
    let closed = v6.local_addr().unwrap().port();
    let other = tempfile::tempdir().unwrap();
    let mut child = AddressChild::start(sshd, other.path(), &format!("http://127.0.0.1:{closed}/"));
    assert_ne!(child.port, closed, "the port held on ::1 is not taken over");
    assert_eq!(through(child.port, "/"), "", "nothing came back");
    assert_eq!(
        child.said_failure(),
        format!(
            "b did not forward 127.0.0.1:{closed}: nothing listens there, or its sshd forwards \
             no TCP"
        )
    );
    let _ = child.close();
    relays_gone(other.path());
}

/// M40-url (16 §6.1): the address child killed (SIGKILL, nothing of it runs) leaves nothing on
/// this machine — the listener gone with it, every relay's ssh ending by itself as the master
/// reads the end of its pipes, and the page's server seeing its held connection end, or, for a
/// server that keeps its half-closed connection and writes nothing, killed by its guard; then, the
/// master gone, a load fails without any new connection, said as the session's end; and a port
/// nothing listens on behind B is said as a forwarding B refused.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "SOPEN_TEST_TUNNEL_ONLY is read by a debug build only: a release build would open the window"
)]
fn m40_url_a_killed_child_leaves_nothing_and_failures_are_said() {
    let Some(sshd) = PrivateSshd::start() else {
        return;
    };
    if master(&sshd).is_none() {
        return;
    }
    let before = sshd.seen();
    let page = PageOnB::start();
    let tmp = tempfile::tempdir().unwrap();
    let mut child = AddressChild::start(
        &sshd,
        tmp.path(),
        &format!("http://127.0.0.1:{}/", page.port),
    );
    let port = child.port;
    let mut held = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    std::io::Write::write_all(&mut held, b"GET /hold-killed HTTP/1.0\r\n\r\n").unwrap();
    page.wait_for("GET /hold-killed HTTP/1.0");
    // And one to a server that ignores the end of its input: it keeps the connection, writes
    // nothing (the relay's ssh then has no channel end to wait for).
    let mut mute = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    std::io::Write::write_all(&mut mute, b"GET /hold-mute HTTP/1.0\r\n\r\n").unwrap();
    page.wait_for("GET /hold-mute HTTP/1.0");
    let pid = child.child.0.as_ref().unwrap().id();
    let killed = std::time::Instant::now();
    // SAFETY: a plain kill(2) on the child this test started.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    let _ = ended(&mut child.child);
    page.wait_for("eof /hold-killed");
    page.wait_for("eof /hold-mute");
    relays_gone(tmp.path());
    // The mute server holds its end 45 s: its relay's ssh went by its guard, not by the server.
    assert!(
        killed.elapsed() < std::time::Duration::from_secs(20),
        "the relays' ssh ended {:?} after the kill",
        killed.elapsed()
    );
    drop(mute);
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
        "the listener died with it"
    );
    assert_eq!(sshd.seen(), before, "no connection, no login");

    // A port nothing listens on behind B at 127.0.0.1: refused by B's sshd, said so. Here A and
    // B are one machine, so the port is held on `::1` alone — taken for A's tunnel (its probe),
    // which would otherwise listen on it and be its own relays' target.
    match std::net::TcpListener::bind("[::1]:0") {
        Ok(v6) => refused_forwarding(&sshd, &v6),
        Err(_) => eprintln!("skipping the refused forwarding: no IPv6 loopback here"),
    }

    // The master gone (key authentication still there): a load fails, said as the session's
    // end, with no new connection; `sopen B`'s end (its pipe) then closes the tunnel.
    let third = tempfile::tempdir().unwrap();
    let mut child = AddressChild::start(
        &sshd,
        third.path(),
        &format!("http://127.0.0.1:{}/", page.port),
    );
    let port = child.port;
    let exit = sshd
        .ssh()
        .arg("-S")
        .arg(sshd.control())
        .args(["-O", "exit", "b"])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(exit.success());
    assert_eq!(through(port, "/"), "", "nothing came back");
    assert_eq!(child.said_failure(), "the session to b has ended");
    assert_eq!(child.end_session(), "the session to b has ended");
    refusing(port);
    relays_gone(third.path());
    freed_with_the_child(&mut child, port);
    assert_eq!(sshd.seen(), before, "no connection, no login");
}

/// The tunnel's port after the session's end: still bound — nobody else can take it — and
/// refusing: a connection accepted and closed at once, nothing sent back (a ceiling of 10 s for
/// the refusal to start).
fn refusing(port: u16) {
    use std::io::Read as _;
    let ended = std::time::Instant::now();
    loop {
        let mut refused = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _ = std::io::Write::write_all(&mut refused, b"GET / HTTP/1.0\r\n\r\n");
        let _ = refused.set_read_timeout(Some(std::time::Duration::from_secs(10)));
        let mut got = Vec::new();
        let closed = match refused.read_to_end(&mut got) {
            Ok(_) => got.is_empty(),
            Err(e) => matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ),
        };
        if closed {
            break;
        }
        assert!(
            ended.elapsed() < std::time::Duration::from_secs(10),
            "the tunnel's port still relays: {}",
            text(&got)
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        std::net::TcpListener::bind(("127.0.0.1", port)).is_err(),
        "the port stays the tunnel's while its window is up"
    );
}

/// Nothing listens on the port once the child (its window) is gone, killed here: a connect is
/// refused (a ceiling of 10 s). Not a bind: on Linux a connection the tunnel closed can leave a
/// TIME_WAIT that keeps the port unbindable a while, with no listener on it.
fn freed_with_the_child(child: &mut AddressChild, port: u16) {
    let pid = child.child.0.as_ref().unwrap().id();
    // SAFETY: a plain kill(2) on the child this test started.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    let _ = ended(&mut child.child);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match std::net::TcpStream::connect(("127.0.0.1", port)) {
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => break,
            other => assert!(
                std::time::Instant::now() < until,
                "the port still answers: {other:?}"
            ),
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// M40-url round 2 (16 §6.1, bar 3): the session's end is `sopen B`'s — its pipe's end — never
/// the shared master's, which is not touched here (no `-O exit`; still up after). With the relay
/// cap full — one held to a server that keeps its half-closed connection and writes nothing, 15
/// whose local clients stopped reading an endless body (each copy stuck writing), and a 17th
/// connection in the backlog — the end closes the path to B while the child (its window) runs
/// on: within seconds the port refuses (still bound, accepting and closing, nothing relayed),
/// every relay's ssh and guard group is gone, every local client's connection ends; no new
/// connection to sshd; the port is free once the child goes.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "SOPEN_TEST_TUNNEL_ONLY is read by a debug build only: a release build would open the window"
)]
fn m40_url_the_sessions_end_closes_the_whole_tunnel() {
    use std::io::{Read as _, Write as _};
    let Some(sshd) = PrivateSshd::start() else {
        return;
    };
    if master(&sshd).is_none() {
        return;
    }
    let before = sshd.seen();
    let page = PageOnB::start();
    let tmp = tempfile::tempdir().unwrap();
    let mut child = AddressChild::start(
        &sshd,
        tmp.path(),
        &format!("http://127.0.0.1:{}/", page.port),
    );
    let port = child.port;
    let mut clients = Vec::new();
    let mut mute = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    mute.write_all(b"GET /hold-mute HTTP/1.0\r\n\r\n").unwrap();
    page.wait_for("GET /hold-mute HTTP/1.0");
    clients.push(mute);
    for i in 0..15 {
        let mut stalled = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stalled, "GET /big-{i} HTTP/1.0\r\n\r\n").unwrap();
        page.wait_for(&format!("GET /big-{i} HTTP/1.0"));
        clients.push(stalled);
    }
    // The cap is full: a 17th waits in the backlog.
    let mut waiting = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    waiting.write_all(b"GET /never HTTP/1.0\r\n\r\n").unwrap();
    clients.push(waiting);
    // Let the stalled copies fill the buffers and block.
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert_eq!(child.end_session(), "the session to b has ended");
    refusing(port);
    relays_gone(tmp.path());
    assert!(child.running(), "the child (its window) goes on");
    // Every local client's connection has ended (what was in flight drained first): its end or
    // a reset, never a read that times out.
    for mut client in clients {
        // macOS refuses the option on a socket whose peer has closed (EINVAL): it reads its end
        // at once then.
        let _ = client.set_read_timeout(Some(std::time::Duration::from_secs(20)));
        let mut sink = vec![0u8; 1 << 20];
        loop {
            match client.read(&mut sink) {
                Ok(0) => break,
                Ok(_) => continue,
                Err(e) => {
                    assert!(
                        matches!(
                            e.kind(),
                            std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::ConnectionAborted
                                | std::io::ErrorKind::BrokenPipe
                        ),
                        "the client's connection did not end: {e:?}"
                    );
                    break;
                }
            }
        }
    }
    assert!(!page.log().iter().any(|l| l == "GET /never HTTP/1.0"));
    // The master was never touched: still up, and no new connection or login.
    let check = sshd
        .ssh()
        .arg("-S")
        .arg(sshd.control())
        .args(["-O", "check", "b"])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(check.success(), "the master is still up");
    assert_eq!(sshd.seen(), before, "no connection, no login");
    // The window closes (the child goes): the port is free.
    freed_with_the_child(&mut child, port);
}

/// [`finished`] with `input` on the run's standard input, then its end (none: `/dev/null`).
fn finished_with_input(mut cmd: Command, input: Option<String>, what: &str) -> Output {
    let Some(input) = input else {
        return finished(cmd, what);
    };
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    std::thread::spawn(move || {
        let _ = std::io::Write::write_all(&mut stdin, input.as_bytes());
    });
    let out = child.wait_with_output().unwrap();
    let _ = what;
    out
}

/// `--address` belongs to `--from-origin`, and its SOURCE is the one form the handler writes —
/// an address on B's loopback, its port written — read back and checked again: anything else is
/// a usage error before any ssh or window (16 §6.1: A checks again).
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "SOPEN_TEST_TUNNEL_ONLY is read by a debug build only: a release build would open the window"
)]
fn m40_url_the_address_child_takes_only_bs_loopback() {
    let tmp = tempfile::tempdir().unwrap();
    let child = ["--here", "--from-origin", "b", "--address"];
    for (args, address, code) in [
        (vec!["--here", "--address"], Some("http://127.0.0.1:8/"), 2),
        (child.to_vec(), Some("http://example.com:80/"), 2),
        (child.to_vec(), Some("http://127.0.0.1/"), 2),
        (child.to_vec(), Some("http://u@127.0.0.1:8/"), 2),
        (child.to_vec(), Some("b:/x"), 2),
        (child.to_vec(), None, 2),
        // Never in the command line (`ps` shows it to every user): SOURCE beside it is refused.
        (
            [&child[..], &["--", "http://127.0.0.1:8/"]].concat(),
            Some("http://127.0.0.1:8/"),
            2,
        ),
        (
            [&child[..], &["--hex"]].concat(),
            Some("http://127.0.0.1:8/"),
            2,
        ),
        // The file child still takes no address (review round 1's rule).
        (
            vec!["--here", "--from-origin", "b", "--", "http://127.0.0.1:8/"],
            None,
            2,
        ),
    ] {
        let mut cmd = sopen_command(tmp.path());
        cmd.args(&args)
            .env("PATH", "/nonexistent")
            .env("SOPEN_ORIGIN_CONTROL", "/s/ctl")
            .env("SOPEN_TEST_TUNNEL_ONLY", "1");
        let out = finished_with_input(cmd, address.map(|a| format!("{a}\n")), "address child");
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?} {address:?}: {}",
            text(&out.stderr)
        );
        assert_eq!(text(&out.stdout), "", "{args:?}: no tunnel");
        if args == child && address.is_none() {
            // The whole sentence: no stray run of spaces in it.
            assert_eq!(
                text(&out.stderr),
                "sopen: --from-origin b --address opens an address on b's own loopback, given on \
                 the first line of its input (http://127.0.0.1:PORT/…)\n"
            );
        }
    }
}

/// `--from-origin B` opens B's own files only, by the destination the handler gave, and needs
/// the session's control path: anything else is refused before any ssh.
#[test]
fn from_origin_opens_only_bs_own_files() {
    let tmp = tempfile::tempdir().unwrap();
    for (args, env, code) in [
        (vec!["--here", "--from-origin", "b", "--", "c:/x"], true, 2),
        (
            vec!["--here", "--from-origin", "b", "--", "/local/x"],
            true,
            2,
        ),
        (vec!["--here", "--from-origin", "b", "--", "b:/x"], false, 1),
        (vec!["--from-origin", "b", "--", "b:/x"], true, 2),
    ] {
        let mut cmd = sopen_command(tmp.path());
        cmd.args(&args).env("PATH", "/nonexistent");
        if env {
            cmd.env("SOPEN_ORIGIN_CONTROL", "/s/ctl");
        }
        let out = finished(cmd, "from-origin");
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
}

/// A `--from-origin` child saving an image edit on B (`SOPEN_AUTOSAVE`, the crop of
/// `SOPEN_STATE`), holding before its write (`SOPEN_AUTOSAVE_DELAY_MS`): started, and returned
/// once it says it is waiting — connected to B through the session's master by then.
fn holding_save(
    sshd: &PrivateSshd,
    home: &Path,
    png: &Path,
) -> (Reaped, std::sync::mpsc::Receiver<Vec<u8>>) {
    use std::io::BufRead as _;
    let mut cmd = sopen_command(home);
    cmd.args(["--here", "--from-origin", "b", "--"])
        .arg(format!("b:{}", png.display()))
        .env("PATH", &sshd.path)
        .env("SOPEN_ORIGIN_CONTROL", sshd.control())
        .env("SOPEN_STATE", "rect=0,0,8,8;op=crop")
        .env("SOPEN_AUTOSAVE", "1")
        .env("SOPEN_AUTOSAVE_DELAY_MS", "6000")
        .env("DISPLAY", ":99")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = Reaped(Some(cmd.spawn().unwrap()));
    let stdout = collected(child.0.as_mut().unwrap().stdout.take());
    let mut stderr = std::io::BufReader::new(child.0.as_mut().unwrap().stderr.take().unwrap());
    let mut said = String::new();
    loop {
        let mut line = String::new();
        assert!(
            stderr.read_line(&mut line).unwrap() > 0,
            "ended first: {said}"
        );
        said.push_str(&line);
        if line.starts_with("waiting ") {
            break;
        }
    }
    // The rest of what it says, to its end.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut rest = said.into_bytes();
        let _ = std::io::Read::read_to_end(&mut stderr, &mut rest);
        let _ = tx.send(rest);
    });
    let _ = stdout;
    (child, rx)
}

/// The child's exit (a ceiling only).
fn ended(child: &mut Reaped) -> std::process::ExitStatus {
    let until = std::time::Instant::now() + HANG_GUARD;
    loop {
        if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
            child.0 = None;
            return status;
        }
        assert!(std::time::Instant::now() < until, "the child did not end");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// SS-4, data loss (16 §6): the owner logs out of B with a window from B still open, then Saves
/// there — the Save lands: the window's own SFTP channel keeps the session's master, which
/// would have gone 2 s after the session's last channel without it. And with the master gone
/// before the Save, it fails as `the session to b has ended`, B's file untouched, the edit kept
/// here (the path the failure names), no new login.
#[test]
fn ss4_a_save_after_logout_lands_and_without_the_master_fails() {
    let Some(sshd) = PrivateSshd::start() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let on_b = tmp.path().join("on-b");
    std::fs::create_dir_all(&on_b).unwrap();
    sshd.wait_connections(1);
    let master = |persist: &str| {
        sshd.ssh()
            .arg("-S")
            .arg(sshd.control())
            .args([
                "-o",
                "ControlMaster=yes",
                "-o",
                &format!("ControlPersist={persist}"),
            ])
            .args(["-f", "-N", "b"])
            .status()
            .unwrap()
            .success()
    };
    if !master("2") {
        assert!(
            std::env::var_os("SOPEN_REQUIRE_SSHD").is_none(),
            "the sshd refused the login"
        );
        eprintln!("skipping: the private sshd refused the login");
        return;
    }
    // The session: a channel on the master, as `sopen b`'s is.
    let mut session = Reaped(Some(
        sshd.ssh()
            .arg("-S")
            .arg(sshd.control())
            .args(["-o", "RemoteCommand=none", "-T", "b", "--", "sleep 600"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    ));
    let png = on_b.join("from-b.png");
    small_png(&png);
    let before = sshd.seen();
    let (mut child, said) = holding_save(&sshd, tmp.path(), &png);
    // Log out: the session's channel ends; the window's stays.
    session.0.as_mut().unwrap().kill().unwrap();
    session.0.as_mut().unwrap().wait().unwrap();
    session.0 = None;
    let status = ended(&mut child);
    let said = text(&said.recv_timeout(HANG_GUARD).unwrap());
    assert!(status.success(), "{said}");
    let saved = image::open(&png).unwrap();
    assert_eq!(
        (saved.width(), saved.height()),
        (8, 8),
        "the crop landed on B"
    );
    assert_eq!(sshd.seen(), before, "through the master, nothing new");

    // The first one is held by the session's command, which runs on at B: a start while it is
    // there would have no socket, and stay for good.
    let gone = sshd
        .ssh()
        .arg("-S")
        .arg(sshd.control())
        .args(["-O", "exit", "b"])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(gone.success());
    let until = std::time::Instant::now() + HANG_GUARD;
    while sshd.control().exists() {
        assert!(std::time::Instant::now() < until, "the first master stays");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The master gone before the Save: the Save fails as the session's end, nothing written.
    assert!(master("120"));
    small_png(&png);
    let original = std::fs::read(&png).unwrap();
    let before = sshd.seen();
    let (mut child, said) = holding_save(&sshd, tmp.path(), &png);
    let exit = sshd
        .ssh()
        .arg("-S")
        .arg(sshd.control())
        .args(["-O", "exit", "b"])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(exit.success());
    let status = ended(&mut child);
    let said = text(&said.recv_timeout(HANG_GUARD).unwrap());
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(said.contains("the session to b has ended"), "{said}");
    assert_eq!(std::fs::read(&png).unwrap(), original, "B's file untouched");
    // The edit is kept here, where the failure says.
    let kept = said
        .split("your edit is at ")
        .nth(1)
        .map(|rest| rest.lines().next().unwrap().trim().to_string())
        .unwrap_or_else(|| panic!("no kept edit named: {said}"));
    let kept = image::open(&kept).unwrap();
    assert_eq!((kept.width(), kept.height()), (8, 8), "the edit is kept");
    assert_eq!(sshd.seen(), before, "no new connection, no authentication");
}

/// Review round 1: a probe that floods is cut at its byte bound and killed — one warning, a plain
/// session, no hang.
#[test]
fn ss1_a_flooding_probe_is_cut_and_the_session_is_plain() {
    let Some(server) = sftp_server() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let mut cmd = ssh.command(tmp.path(), &["ssh", "box"]);
    cmd.env("FAKE_PROBE_FLOOD", "1");
    let out = finished(cmd, "sopen ssh box");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    assert!(lines[0].contains("said more than 65536 bytes"), "{stderr}");
    assert!(lines[0].contains("a plain session"), "{stderr}");
    assert!(ssh.file("session").contains("sock=unset\n"));
    assert!(ssh.forward().is_none());
}

/// A `--from-origin box` run of a file on the stand-in's B (`b/…`), the master's control path
/// handed to it: `SOPEN_LIST=1` for a folder, or `env` for whatever else the test asks.
fn from_origin_on_stand_in(
    ssh: &OriginSsh,
    home: &Path,
    source: &str,
    env: &[(&str, &str)],
) -> Output {
    let mut cmd = sopen_command(home);
    cmd.args(["--here", "--from-origin", "box", "--", source])
        .env("PATH", &ssh.path)
        .env("SOPEN_ORIGIN_CONTROL", ssh.cm())
        .env("DISPLAY", ":99");
    for (k, v) in env {
        cmd.env(k, v);
    }
    finished(cmd, "sopen --from-origin box")
}

/// Review round 1 (SS-4, master-only, with no sshd): the child's SFTP channel is exactly the
/// master-only ssh — no `-p 9`, `RemoteCommand=none` — and with the master gone the child ends
/// with `the session to box has ended`, never starting a master (no `-f -N`).
#[test]
fn ss4_master_only_on_the_stand_in() {
    let Some(server) = sftp_server() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let folder = ssh.dir.join("b/folder");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("from-b.txt"), b"x").unwrap();
    std::fs::write(ssh.dir.join("master"), b"").unwrap();
    let source = format!("box:{}", folder.display());
    let out = from_origin_on_stand_in(&ssh, tmp.path(), &source, &[("SOPEN_LIST", "1")]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("from-b"),
        "{}",
        text(&out.stdout)
    );
    let cm = ssh.cm();
    let subsystem: Vec<Vec<String>> = ssh
        .calls()
        .into_iter()
        .filter(|c| c.contains(&"-s".to_string()))
        .collect();
    assert!(!subsystem.is_empty());
    for call in &subsystem {
        assert_eq!(
            call,
            &[
                "-S",
                &cm,
                "-o",
                "ControlMaster=no",
                "-o",
                "ProxyCommand=false",
                "-o",
                "BatchMode=yes",
                "-o",
                "RemoteCommand=none",
                "-T",
                "-s",
                "box",
                "--",
                "sftp"
            ]
        );
    }
    assert!(!ssh.calls().iter().any(|c| c.contains(&"-G".to_string())));
    std::fs::remove_file(ssh.dir.join("calls")).unwrap();
    std::fs::remove_file(ssh.dir.join("master")).unwrap();
    let out = from_origin_on_stand_in(&ssh, tmp.path(), &source, &[("SOPEN_LIST", "1")]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("the session to box has ended"),
        "{}",
        text(&out.stderr)
    );
    let calls = ssh.calls();
    assert!(
        !calls.iter().any(|c| c.contains(&"-N".to_string())),
        "{calls:?}"
    );
    assert!(
        !calls.iter().any(|c| c.contains(&"-s".to_string())),
        "{calls:?}"
    );
    assert!(ssh.file("logins").is_empty());
}

/// Review round 1 (SS-4: text from B opens in xtools's editor): a `--from-origin` run reads the
/// window's hooks for text as a run on terminals does — a hook it cannot read stops it before
/// any window — where a run without terminals would hand the text to an editor (refused).
#[test]
fn ss4_text_from_b_takes_xtools_route() {
    let Some(server) = sftp_server() else { return };
    let tmp = tempfile::tempdir().unwrap();
    let ssh = OriginSsh::new(tmp.path(), server);
    let folder = ssh.dir.join("b/folder");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("note.txt"), b"a note\n").unwrap();
    std::fs::write(ssh.dir.join("master"), b"").unwrap();
    let source = format!("box:{}/note.txt", folder.display());
    let out = from_origin_on_stand_in(&ssh, tmp.path(), &source, &[("SOPEN_STATE", "bogus=1")]);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("SOPEN_STATE: unknown key 'bogus'"),
        "{stderr}"
    );
    assert!(!stderr.contains("not offered"), "{stderr}");
}

/// Review round 1: for a B named `https`, `B://host/x` is an address to A — a `--from-origin` run
/// refuses it (exit 2) before anything is opened, the browser never started.
#[test]
fn from_origin_never_opens_an_address() {
    let tmp = tempfile::tempdir().unwrap();
    let record = tmp.path().join("browser-ran");
    let browser = tmp.path().join("browser");
    write_stub(&browser, format!("#!/bin/sh\n: > '{}'\n", record.display()));
    for (dest, source) in [
        ("https", "https://evil.example/x"),
        ("http", "http://127.0.0.1:1/"),
    ] {
        let mut cmd = sopen_command(tmp.path());
        cmd.args(["--here", "--from-origin", dest, "--", source])
            .env("PATH", "/nonexistent")
            .env("SOPEN_ORIGIN_CONTROL", "/s/ctl")
            .env("SOPEN_WEB", "off")
            .env("SOPEN_BROWSER", &browser)
            .env("DISPLAY", ":99");
        let out = finished(cmd, "from-origin address");
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{source}: {stderr}");
        assert!(
            stderr.contains("opens") && stderr.contains("own files"),
            "{stderr}"
        );
        assert!(!record.exists(), "{source}: the browser ran");
    }
}
