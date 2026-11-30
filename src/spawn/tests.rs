//! [`super::start`]: the streams and the descriptors handed on, the program's lookup and
//! environment, what is refused, the session, the signals, a reaped child, and — on macOS — no
//! fork of this process (F-git-kill).

use super::{start, Stream, Streams};
use std::io::{Read as _, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::process::Command;

const NULL: Streams = Streams {
    stdin: Stream::Null,
    stdout: Stream::Null,
    stderr: Stream::Null,
};

/// Only stdout piped.
const OUT: Streams = Streams {
    stdout: Stream::Piped,
    ..NULL
};

/// `cmd` started with [`OUT`]: what it printed, and whether it succeeded.
fn output(cmd: Command, own: bool) -> (String, bool) {
    let mut child = start(cmd, OUT, own).unwrap();
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    (out, child.wait().unwrap().success())
}

/// `/bin/sh -c <script>`.
fn sh(script: &str) -> Command {
    let mut c = Command::new("/bin/sh");
    c.args(["-c", script]);
    c
}

/// A pipe each way, `/dev/null` (input at its end at once, output dropped), and the exit.
#[test]
fn the_streams_go_where_they_are_asked() {
    let piped = Streams {
        stdin: Stream::Piped,
        stdout: Stream::Piped,
        stderr: Stream::Piped,
    };
    for own in [true, false] {
        let c = sh("read line; echo \"out $line\"; echo err >&2; exit 3");
        let mut child = start(c, piped, own).unwrap();
        child.stdin.take().unwrap().write_all(b"x\n").unwrap();
        let (mut out, mut err) = (String::new(), String::new());
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut err)
            .unwrap();
        assert_eq!((out.as_str(), err.as_str()), ("out x\n", "err\n"), "{own}");
        assert_eq!(child.wait().unwrap().code(), Some(3), "{own}");

        let c = sh("if read line; then exit 1; fi; echo dropped; echo dropped >&2");
        let mut child = start(c, NULL, own).unwrap();
        assert!(child.stdout.is_none() && child.stderr.is_none());
        assert_eq!(child.wait().unwrap().code(), Some(0), "{own}");
    }
}

/// A descriptor this process holds without close-on-exec is not the child's on macOS: only its
/// three streams are (`POSIX_SPAWN_CLOEXEC_DEFAULT`); an inherited stream still is.
#[cfg(target_os = "macos")]
#[test]
fn a_descriptor_not_marked_close_on_exec_is_not_the_childs() {
    use std::os::fd::AsRawFd as _;
    let file = std::fs::File::open("/dev/null").unwrap();
    // SAFETY: a new descriptor, at 200 or above, without FD_CLOEXEC; closed below.
    let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 200) };
    assert!(fd >= 200);
    for own in [true, false] {
        let c = sh(&format!(
            "if [ -e /dev/fd/{fd} ]; then echo leaked; else echo kept; fi"
        ));
        assert_eq!(output(c, own), ("kept\n".into(), true), "{own}");
    }
    // SAFETY: the descriptor made above.
    unsafe { libc::close(fd) };
    let inherited = Streams {
        stderr: Stream::Inherit,
        ..OUT
    };
    let mut child = start(sh("[ -e /dev/fd/2 ] && echo two"), inherited, true).unwrap();
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(out, "two\n");
}

/// With this process's standard input and output closed, a pipe's ends could be descriptors 0
/// and 1: still the child's input is `/dev/null` and its output the pipe. Alone in a child
/// process: the standard descriptors are the whole process's.
#[test]
fn closed_standard_descriptors_still_give_the_child_its_streams() {
    let test = "spawn::tests::closed_standard_descriptors_still_give_the_child_its_streams";
    if crate::testutil::rerun_alone(test) {
        return;
    }
    // SAFETY: copies kept above 2 (close-on-exec), the standard ones closed, then put back.
    let saved = unsafe {
        let saved = [
            libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3),
            libc::fcntl(1, libc::F_DUPFD_CLOEXEC, 3),
        ];
        libc::close(0);
        libc::close(1);
        saved
    };
    let script = "if read line; then echo read; else echo out; fi";
    let got = start(sh(script), OUT, true).map(|mut child| {
        let mut out = String::new();
        let _ = child.stdout.take().unwrap().read_to_string(&mut out);
        (out, child.wait().map(|s| s.success()))
    });
    // SAFETY: back as they were.
    unsafe {
        libc::dup2(saved[0], 0);
        libc::dup2(saved[1], 1);
        libc::close(saved[0]);
        libc::close(saved[1]);
    }
    let (out, ok) = got.unwrap();
    assert_eq!((out.as_str(), ok.unwrap()), ("out\n", true));
}

/// A bare name is looked up on the child's `PATH`; the command's environment changes are the
/// child's; a program found nowhere is "not found" (the runner's missing git).
#[test]
fn the_program_runs_from_the_childs_path_with_its_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    crate::testutil::write_stub(
        bin.join("stand-in"),
        "#!/bin/sh\nprintf '%s|%s' \"$SOPEN_SPAWN_SET\" \"${HOME-unset}\"\n",
    );
    let mut c = Command::new("stand-in");
    c.env("PATH", &bin)
        .env("SOPEN_SPAWN_SET", "set")
        .env_remove("HOME");
    assert_eq!(output(c, true), ("set|unset".into(), true));

    let mut c = Command::new("sopen-spawn-no-such-program");
    c.env("PATH", &bin);
    let err = start(c, NULL, true).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound, "{err}");
}

/// As execvp: a file that is not a program (no `#!`) runs under `/bin/sh`; past a `PATH` entry
/// that is not there, a loop of links, or a file not ours to run, the next entry; every entry
/// refused is "permission denied". macOS only: on Linux `start` is std's, and so is its lookup.
#[cfg(target_os = "macos")]
#[test]
fn the_path_lookup_is_execvps() {
    use std::os::unix::fs::PermissionsExt as _;
    let tmp = tempfile::tempdir().unwrap();
    let (looped, denied, bin) = (
        tmp.path().join("looped"),
        tmp.path().join("denied"),
        tmp.path().join("bin"),
    );
    for dir in [&looped, &denied, &bin] {
        std::fs::create_dir(dir).unwrap();
    }
    std::os::unix::fs::symlink("stand-in", looped.join("stand-in")).unwrap();
    crate::testutil::write_stub(denied.join("stand-in"), "#!/bin/sh\necho denied\n");
    std::fs::set_permissions(
        denied.join("stand-in"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    // No `#!`: execvp runs it under `/bin/sh`.
    crate::testutil::write_stub(bin.join("stand-in"), "echo \"ran $1\"\n");
    let path = format!(
        "/nonexistent:{}:{}:{}",
        looped.display(),
        denied.display(),
        bin.display()
    );
    let mut c = Command::new("stand-in");
    c.arg("here").env("PATH", &path);
    assert_eq!(output(c, true), ("ran here\n".into(), true));

    let mut c = Command::new("stand-in");
    c.env("PATH", format!("/nonexistent:{}", denied.display()));
    let err = start(c, NULL, true).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{err}");
}

/// A directory is refused, saying why: no caller sets one (git's commands take `-C`), and the
/// macOS call for it is newer than some of sopen's targets.
#[test]
fn a_directory_is_refused() {
    let mut c = Command::new("true");
    c.current_dir("/");
    let err = start(c, NULL, true).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Unsupported, "{err}");
    assert!(err.to_string().contains("directory"), "{err}");
}

/// A variable whose name holds `=` is refused (it would be read as another name).
#[test]
fn a_name_with_an_equals_sign_is_refused() {
    let mut c = Command::new("true");
    c.env("SOPEN_A=B", "x");
    let err = start(c, NULL, true).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
}

/// With `own_session` the child leads a session of its own, with no controlling terminal;
/// without it, it is in this process's, on its terminal.
#[test]
fn a_session_of_its_own_has_no_terminal() {
    let test = "spawn::tests::a_session_of_its_own_has_no_terminal";
    if crate::testutil::rerun_on_a_terminal(test) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (stub, session) = (dir.path().join("stand-in"), dir.path().join("session"));
    let words = crate::testutil::record_session(&session);
    crate::testutil::write_stub(&stub, format!("#!/bin/sh\n{words}\n"));
    for own in [true, false] {
        let mut child = start(Command::new(&stub), NULL, own).unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(crate::testutil::own_session(&session), own, "{own}");
    }
}

/// In a session of its own the stop's signals are at their defaults though this process ignores
/// one (a sopen started under `nohup`); in this process's it is ignored there too. Alone in a
/// child process: a disposition is the whole process's.
#[test]
fn a_session_of_its_own_takes_the_stops_signals_at_their_defaults() {
    let test = "spawn::tests::a_session_of_its_own_takes_the_stops_signals_at_their_defaults";
    if crate::testutil::rerun_alone(test) {
        return;
    }
    // SAFETY: this process runs this test alone.
    unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    for own in [true, false] {
        let status = start(sh("kill -HUP $$; exit 0"), NULL, own)
            .unwrap()
            .wait()
            .unwrap();
        let want = own.then_some(libc::SIGHUP);
        assert_eq!(status.signal(), want, "{own}: {status}");
    }
}

/// A signal the starting thread blocks is not blocked in the child: SIGTERM, a stop's, reaches
/// git, which cleans up. std's `Command`, the control, hands its mask on (the child survives).
#[test]
fn the_starting_threads_blocked_signals_are_not_the_childs() {
    let script = "kill -TERM $$; exit 0";
    let (started, control) = std::thread::spawn(move || {
        // SAFETY: an initialised set with one valid signal, blocked on this new thread only.
        unsafe {
            let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
            libc::sigemptyset(set.as_mut_ptr());
            libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut());
        }
        let started: Vec<_> = [true, false]
            .into_iter()
            .map(|own| start(sh(script), NULL, own).unwrap().wait().unwrap())
            .collect();
        (started, sh(script).status().unwrap())
    })
    .join()
    .unwrap();
    for status in started {
        assert_eq!(status.signal(), Some(libc::SIGTERM), "{status}");
    }
    assert_eq!(control.code(), Some(0), "the control: {control}");
}

/// Once reaped, a child's pid may be another process's: `kill` sends nothing then (`Ok`, as
/// std's), and the status stays what it was.
#[test]
fn a_reaped_child_is_never_signalled() {
    let mut child = start(Command::new("true"), NULL, true).unwrap();
    assert!(child.wait().unwrap().success());
    assert!(child.kill().is_ok());
    assert!(child.try_wait().unwrap().is_some_and(|s| s.success()));
}

/// F-git-kill: on macOS a start never forks this process — a fork there can be ended by SIGKILL
/// before its exec (the module's header) — and neither does std's `Command` with
/// `process_group(0)` (the editors', the address's and `sopen stems`' starts: std's own
/// `posix_spawn`). A fork handler on this thread counts; std's starts that do fork — a bare name
/// with `PATH` changed, a `pre_exec` — check that it counts. Alone in a child process: those two
/// forks are the very thing that can die in a process with threads.
#[cfg(target_os = "macos")]
#[test]
fn a_start_never_forks_this_process() {
    use std::os::unix::process::CommandExt as _;
    let test = "spawn::tests::a_start_never_forks_this_process";
    if crate::testutil::rerun_alone(test) {
        return;
    }
    let before = crate::testutil::forks_here();
    for own in [true, false] {
        let mut child = start(Command::new("true"), NULL, own).unwrap();
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(crate::testutil::forks_here(), before, "a start forked");
    let grouped = Command::new("/usr/bin/true")
        .process_group(0)
        .status()
        .unwrap();
    assert!(grouped.success());
    assert_eq!(
        crate::testutil::forks_here(),
        before,
        "std forked a process_group(0) start"
    );
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = Command::new("true").env("PATH", path).status().unwrap();
    assert!(found.success());
    assert_eq!(crate::testutil::forks_here(), before + 1, "the count: PATH");
    let mut hooked = Command::new("/usr/bin/true");
    // SAFETY: a closure that does nothing.
    unsafe { hooked.pre_exec(|| Ok(())) };
    assert!(hooked.status().unwrap().success());
    assert_eq!(
        crate::testutil::forks_here(),
        before + 2,
        "the count: pre_exec"
    );
}
