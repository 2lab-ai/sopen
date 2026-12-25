//! Support shared by the unit tests.

use crate::remote::{LocalFs, RemoteFs};
use anyhow::Result;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

mod held;
mod signals;
mod stub;
pub use held::HeldChild;
pub use signals::default_signals;
pub use stub::write_stub;

#[cfg(target_os = "macos")]
thread_local! {
    /// The forks this thread has made since [`forks_here`] was first called (F-git-kill).
    static FORKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times this thread has called `fork` since the first call of this, on any thread:
/// a `pthread_atfork` handler counts each fork on the thread that makes it, so other tests'
/// forks meanwhile never count here. `posix_spawn` runs no fork handlers, and no count. macOS
/// only: where `crate::spawn` forks no more (the `libc` crate has no `pthread_atfork` for Linux).
#[cfg(target_os = "macos")]
pub fn forks_here() -> u64 {
    extern "C" fn count() {
        FORKS.with(|n| n.set(n.get() + 1));
    }
    static HANDLER: std::sync::Once = std::sync::Once::new();
    // SAFETY: registers a handler that only bumps a thread-local counter without a destructor.
    HANDLER.call_once(|| assert_eq!(unsafe { libc::pthread_atfork(Some(count), None, None) }, 0));
    FORKS.with(|n| n.get())
}

/// Set in the child [`rerun_under_umask_022`] starts, to the name of the test it runs.
const CHILD: &str = "SOPEN_TEST_UMASK_CHILD";

/// For tests that assert modes: those must not pass only because the umask happens to be
/// strict (under 077 plain creation already gives 0600 / 0700). Called first in such a test.
/// In the test process it runs `test` (its full path) again in a child process whose umask is
/// 022 — `sh` sets it, then execs this test binary — asserts that the child passed, and returns
/// `true`: the caller returns. In that child it checks that plain creation there gives
/// 0644 / 0755 and returns `false`: the caller runs its body. The test process's own umask is
/// never changed (it is shared by every test running in it).
pub fn rerun_under_umask_022(test: &str) -> bool {
    if std::env::var(CHILD).is_ok_and(|t| t == test) {
        let tmp = tempfile::tempdir().unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let (file, dir) = (tmp.path().join("plain"), tmp.path().join("plain-dir"));
        std::fs::File::create(&file).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(
            (mode(&file), mode(&dir)),
            (0o644, 0o755),
            "umask 022 in the child"
        );
        return false;
    }
    let exe = std::env::current_exe().unwrap();
    let out = Command::new("/bin/sh")
        .args(["-c", "umask 022 && exec \"$0\" \"$@\""])
        .arg(&exe)
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, test)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{test} under umask 022:\n{text}");
    assert!(
        text.contains("1 passed"),
        "{test} did not run in the child:\n{text}"
    );
    true
}

/// Set in the child [`rerun_on_a_terminal`] starts, to the name of the test it runs.
const ON_A_TERMINAL: &str = "SOPEN_TEST_ON_A_TERMINAL_CHILD";

/// For tests of what a child keeps of sopen's controlling terminal, which the test process may
/// not have (CI, an agent's shell: then every child looks as if it had none). Called first in
/// such a test. In the test process it runs `test` (its full path) again in a child process that
/// leads a session of its own whose controlling terminal is a pty made here, asserts that the
/// child passed, and returns `true`: the caller returns. In that child it returns `false`: the
/// caller runs its body, its stand-ins' parent on that terminal ([`own_session`]).
pub fn rerun_on_a_terminal(test: &str) -> bool {
    use std::os::unix::process::CommandExt as _;
    if std::env::var(ON_A_TERMINAL).is_ok_and(|t| t == test) {
        return false;
    }
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: two out-pointers to live ints; no name, termios or size asked for.
    let made = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(made, 0, "openpty: {}", std::io::Error::last_os_error());
    for fd in [master, slave] {
        // SAFETY: fcntl on a descriptor openpty just returned: no other child inherits it.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(ON_A_TERMINAL, test)
        .stdin(std::process::Stdio::null());
    // SAFETY: setsid and ioctl are async-signal-safe, as `pre_exec` requires; `slave` is open
    // until the child has been waited for.
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() == -1 || libc::ioctl(slave, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let out = cmd.output();
    // SAFETY: the pty's two descriptors, this function's own.
    unsafe {
        libc::close(master);
        libc::close(slave);
    }
    let out = out.unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{test} on a terminal:\n{text}");
    assert!(
        text.contains("1 passed"),
        "{test} did not run in the child:\n{text}"
    );
    true
}

/// Set in the child [`rerun_alone`] starts, to the name of the test it runs.
const ALONE: &str = "SOPEN_TEST_ALONE_CHILD";

/// For tests that fork all along: a child forked from the test process holds a copy of every
/// descriptor open in it until that child execs, so such a test would hold other tests' files,
/// pipes and locks open meanwhile. Called first in such a test. In the test process it runs `test`
/// (its full path) again, alone, in a child process of this test binary, asserts that the child
/// passed, and returns `true`: the caller returns. In that child it returns `false`: the caller
/// runs its body, its forks reaching no other test's descriptors.
pub fn rerun_alone(test: &str) -> bool {
    if std::env::var(ALONE).is_ok_and(|t| t == test) {
        return false;
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(ALONE, test)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{test} alone:\n{text}");
    assert!(
        text.contains("1 passed"),
        "{test} did not run in the child:\n{text}"
    );
    true
}

/// Shell words a stand-in runs to record in `file` what it kept of its parent's controlling
/// terminal: its pid, its process group, its controlling terminal and its parent's (`ps`'s
/// `tty`: `??` on macOS and `?` on Linux for none). Read by [`own_session`].
pub fn record_session(file: &Path) -> String {
    format!(
        "printf '%s %s %s %s\\n' $$ \"$(ps -o pgid= -p $$ | tr -d ' ')\" \
         \"$(ps -o tty= -p $$ | tr -d ' ')\" \"$(ps -o tty= -p $PPID | tr -d ' ')\" > {}",
        file.display()
    )
}

/// What a stand-in recorded with [`record_session`], its parent on a terminal (asserted:
/// [`rerun_on_a_terminal`]'s child): `true` for a session of its own — no controlling terminal,
/// its own process group — and `false` for its parent's, on the same terminal; anything else (a
/// process group of its own that keeps the terminal, `setpgid` without `setsid`) fails.
pub fn own_session(file: &Path) -> bool {
    let said = std::fs::read_to_string(file).unwrap();
    let words: Vec<&str> = said.split_whitespace().collect();
    let [pid, group, tty, parent] = words[..] else {
        panic!("a session's record: {said:?}");
    };
    let none = |t: &str| t == "??" || t == "?";
    assert!(!none(parent), "the parent is on a terminal: {said}");
    match (none(tty), pid == group) {
        (true, true) => true,
        (false, false) if tty == parent => false,
        _ => panic!("neither a session of its own nor its parent's: {said}"),
    }
}

/// [`write_stub`]'s point (#176's follow-up): stubs, each started once as soon as it is written —
/// no warm-up, no retry — while eight other threads start children all along, each child waiting
/// 1 ms between its fork and its exec (as a `pre_exec` or a loaded machine makes it). Written with
/// `fs::write` and `set_permissions` instead, Linux refuses some of those starts as busy (ETXTBSY:
/// a child forked while the stub was open for writing still holds its descriptor; so placed, 19
/// runs of this test in 20 failed on 4 CPUs of an aarch64 container, 20 of 20 with 200 stubs, and
/// none of 20 as written). 50 stubs on Linux; 5 elsewhere: macOS starts a script still open for
/// writing, so there this passes either way — the proof there is that the test process never
/// opens a stub for writing — and it takes 0.2–0.7 s over the first start of each new executable
/// (it checks the file). It runs alone in a child process ([`rerun_alone`]): its forks would hold
/// every other test's descriptors for a millisecond or more each.
#[test]
fn stubs_start_as_soon_as_written_while_other_threads_fork() {
    if rerun_alone("testutil::stubs_start_as_soon_as_written_while_other_threads_fork") {
        return;
    }
    let count = if cfg!(target_os = "linux") { 50 } else { 5 };
    let seen = burst(|path, bytes| write_stub(path, bytes), count);
    assert!(
        seen.failed.is_empty(),
        "starts that failed: {:#?}",
        seen.failed
    );
    assert!(
        seen.competing > 0,
        "no competing start ran during the burst: it proved nothing"
    );
}

/// What a [`burst`] saw.
struct Burst {
    /// The stubs' starts that failed or said the wrong thing, then the competing starts that
    /// failed (each thread's first, with how many more).
    failed: Vec<String>,
    /// How many competing starts ran to a good end during the burst.
    competing: usize,
}

/// Writes `count` stubs with `place`, each started once right after it is written, while eight
/// other threads start children through `fork` (a `Command` with `pre_exec` takes that path), each
/// child waiting 1 ms before its exec: what it saw ([`Burst`]). `place` is
/// [`write_stub`] in the test; it is a parameter only to reproduce what it prevents: on Linux,
/// `|path, bytes| { std::fs::write(path, bytes).unwrap(); std::fs::set_permissions(path,
/// std::fs::Permissions::from_mode(0o755)).unwrap(); }` in its place fails the test.
fn burst(place: fn(&Path, &[u8]), count: usize) -> Burst {
    use std::os::unix::process::CommandExt as _;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    /// Stops the forking threads when the burst ends, a panic in it included.
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let done = AtomicBool::new(false);
    let competing = AtomicUsize::new(0);
    let (mut failed, forkers): (Vec<String>, Vec<Option<String>>) = std::thread::scope(|s| {
        let stop = Stop(&done);
        let forkers: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    // This thread's failed starts: the first said, the rest counted.
                    let (mut first, mut more) = (None, 0);
                    while !done.load(Ordering::Relaxed) {
                        let mut child = Command::new("true");
                        // SAFETY: the closure only sleeps (nanosleep is async-signal-safe).
                        unsafe {
                            child.pre_exec(|| {
                                std::thread::sleep(Duration::from_millis(1));
                                Ok(())
                            });
                        }
                        let why = match child.status() {
                            Ok(status) if status.success() => {
                                competing.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                            Ok(status) => format!("a competing start ended {status}"),
                            Err(e) => format!("a competing start failed: {e}"),
                        };
                        if first.is_none() {
                            first = Some(why);
                        } else {
                            more += 1;
                        }
                    }
                    first.map(|why| format!("{why} ({more} more)"))
                })
            })
            .collect();
        let failed = (0..count)
            .filter_map(|i| {
                let stub = tmp.path().join(format!("stub-{i}"));
                place(&stub, format!("#!/bin/sh\necho {i}\n").as_bytes());
                match Command::new(&stub).output() {
                    Ok(out) if out.stdout == format!("{i}\n").as_bytes() => None,
                    Ok(out) => Some(format!("stub {i}: {out:?}")),
                    Err(e) => Some(format!("stub {i}: {e}")),
                }
            })
            .collect();
        drop(stop);
        let forkers = forkers.into_iter().map(|f| f.join().unwrap()).collect();
        (failed, forkers)
    });
    failed.extend(forkers.into_iter().flatten());
    Burst {
        failed,
        competing: competing.into_inner(),
    }
}

/// Lines [`stand_ins_are_written_only_through_write_stub`] lets make a file or folder executable,
/// by file and a piece of the statement (blanks aside, its mode in it), each with why it is no
/// stand-in: folders it does not see made just before, data files never started, production code.
const MODE_ALLOWED: &[(&str, &str, &str)] = &[
    (
        "src/main.rs",
        "set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o555)",
        "the test's temporary folder, made read-only",
    ),
    (
        "src/main.rs",
        "set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o755)",
        "the test's temporary folder, given back",
    ),
    (
        "src/tree/tests.rs",
        "set_permissions(h.join(\"locked\"), std::fs::Permissions::from_mode(0o755)",
        "a folder, given back",
    ),
    (
        "src/gui/browser/tests/s7.rs",
        "set_permissions(&self.0, std::fs::Permissions::from_mode(0o755)",
        "a folder that could not be listed, given back",
    ),
    (
        "src/gui/browser/tests/nt.rs",
        "set_permissions(dir, std::fs::Permissions::from_mode(0o755)",
        "a folder that could not be listed, given back",
    ),
    (
        "src/remote/sftp/treefs/link_tests.rs",
        "set_permissions(shut, std::fs::Permissions::from_mode(0o700)",
        "a folder that could not be listed, given back",
    ),
    (
        "tests/cli.rs",
        "set_permissions(&self.0, std::fs::Permissions::from_mode(0o755)",
        "a folder that could not be listed, given back",
    ),
    (
        "src/gui/hex/tests.rs",
        "(&dir, std::fs::Permissions::from_mode(0o500)",
        "the edits folder, blocked",
    ),
    (
        "src/gui/hex/tests.rs",
        "(dir, std::fs::Permissions::from_mode(0o700)",
        "the edits folder, unblocked",
    ),
    (
        "src/gui/binary/tests.rs",
        "(staging, std::fs::Permissions::from_mode(0o500)",
        "a staging folder, made read-only",
    ),
    (
        "src/gui/binary/tests.rs",
        "(&kept, std::fs::Permissions::from_mode(0o700)",
        "a private folder, given back",
    ),
    (
        "tests/cli.rs",
        "(&staging, std::fs::Permissions::from_mode(0o500)",
        "a save's staging folder, made read-only",
    ),
    (
        "tests/cli.rs",
        "(&staging, std::fs::Permissions::from_mode(0o700)",
        "a save's staging folder, given back",
    ),
    (
        "src/remote/tests.rs",
        "(&target, std::fs::Permissions::from_mode(0o750)",
        "a data file whose mode a write keeps; never started",
    ),
    (
        "src/remote/tests.rs",
        "(&target, std::fs::Permissions::from_mode(0o4755)",
        "a data file whose setuid bit a write keeps; never started",
    ),
    (
        "src/git/tests/actions.rs",
        "(dir.join(\"run.sh\"), std::fs::Permissions::from_mode(0o755)",
        "data whose mode a commit records; never started",
    ),
    (
        "src/git/tests/actions.rs",
        "(dir.join(\"u.txt\"), std::fs::Permissions::from_mode(0o755)",
        "an untracked data file a reset keeps; never started",
    ),
    (
        "src/remote/patch/tests.rs",
        "set_permissions(&temp_path, mode)",
        "a data file given another file's mode; never started",
    ),
    (
        "src/gui/browser/tests/s7.rs",
        "set_permissions(&path, std::fs::Permissions::from_mode(m))",
        "notes.txt made unreadable (0o000) and readable again (0o644); never started",
    ),
    (
        "src/remote/sftp.rs",
        "handle.set_permissions(std::fs::Permissions::from_mode(0o700))",
        "production: a private folder",
    ),
    (
        "src/remote/local/trash.rs",
        "dir.set_permissions(std::fs::Permissions::from_mode(0o700))",
        "production: the Trash's folder",
    ),
];

/// The guard on [`write_stub`] (#176's follow-up): no `.rs` file under `src/` or `tests/` makes a
/// file executable by hand, the way the stand-ins were written before. A line fails, by file and
/// line (a split call or statement by its first line), when it
/// - gives `set_permissions` a `from_mode` literal with the owner's x bit, unless on a folder made
///   (`create_dir`, `create_dir_all`) in the 15 lines before; such a literal anywhere else fails
///   as it is;
/// - creates a file with such a builder `.mode` (a `DirBuilder`'s in the same statement is a
///   folder's);
/// - gives a `Permissions` (`.set_mode`, one argument) a literal with the x bit or any computed
///   mode (`perms.mode() | 0o111`), unless for a folder made just before;
/// - changes the mode of a path written just before — in the 8 lines after the statement that
///   writes it ends, by `fs::write`, `File::create` or as `fs::copy`'s destination — with
///   `set_permissions`, `set_mode` or `chmod(` to anything but a literal without the x bit, or
///   runs the chmod command on it (`"chmod"`, `chmod ` in a shell, `"+x"`) with `+x` or a mode
///   with the x bit;
/// - writes again into a stub `write_stub` placed, before the next `fn` (its `pub(…)`, `async`,
///   `const`, `unsafe` aside) or `}` in column 0: `fs::write`, `File::create`, `fs::copy`, or an
///   `.open` with `write`, `append`, `create` or `truncate` (a read-only open is no write). That
///   writes into the same executable inode, a descriptor in the test process again;
///
/// unless the statement is in [`MODE_ALLOWED`]; an entry no statement needs fails too. Each piece
/// of this decides at least one of [`GUARD_FIXTURES`] alone. Not seen: an executable copied with
/// its own mode (`fs::copy` from a real program: telling it from a data copy is noise), a stub
/// written into again through a wrapper of `write_stub` (`script`, `stand_in`, …) or from another
/// function, a mode computed far from its use, `cp`, `install` or `ln` run by hand, a chmod whose
/// path is not named within its 5 lines, and macros. This file is not read: it is this guard's
/// patterns and fixtures ([`the_guard_tells_each_shape`]); `write_stub` itself is in `stub.rs`.
#[test]
fn stand_ins_are_written_only_through_write_stub() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "tests"] {
        rust_files(&root.join(dir), &mut files);
    }
    files.sort();
    let mut found = Vec::new();
    let mut used = vec![false; MODE_ALLOWED.len()];
    for file in &files {
        let rel = file.strip_prefix(root).unwrap().to_str().unwrap();
        if rel == "src/testutil.rs" {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (n, why) in mode_offences(&lines) {
            let site = statement(&lines, n);
            let allowed = MODE_ALLOWED.iter().position(|(f, piece, _)| {
                *f == rel && site.contains(&piece.split_whitespace().collect::<String>())
            });
            match allowed {
                Some(k) => used[k] = true,
                None => found.push(format!("{rel}:{}: {why}: {}", n + 1, lines[n].trim())),
            }
        }
    }
    for (k, (file, piece, _)) in MODE_ALLOWED.iter().enumerate() {
        if !used[k] {
            found.push(format!(
                "{file}: MODE_ALLOWED's {piece:?} matches no statement any more"
            ));
        }
    }
    assert!(
        found.is_empty(),
        "write these with testutil::write_stub, or allow them in MODE_ALLOWED with why:\n{}",
        found.join("\n")
    );
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, into: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            into.push(path);
        }
    }
}

/// The lines (0-based) of one file that make a file executable by hand
/// ([`stand_ins_are_written_only_through_write_stub`]), each with what it does. A call split over
/// lines is named by the line it starts on.
fn mode_offences(lines: &[&str]) -> Vec<(usize, &'static str)> {
    let code = |i: usize| lines[i].split("//").next().unwrap_or("");
    // What follows `call(` on line `i`, the next lines joined to it.
    let after = |i: usize, call: &str| -> Option<String> {
        let at = code(i).find(call)? + call.len();
        let mut s = code(i)[at..].to_string();
        for j in i + 1..(i + 6).min(lines.len()) {
            s.push(' ');
            s.push_str(code(j));
        }
        Some(s)
    };
    // Argument `n` of the first `call(` on line `i`.
    let arg = |i: usize, call: &str, n: usize| after(i, call).and_then(|a| nth_arg(&a, n));
    // The path a line writes, as `fs::write`, `File::create` or `fs::copy` (its destination)
    // names it.
    let written = |i: usize| {
        [("fs::write(", 0), ("File::create(", 0), ("fs::copy(", 1)]
            .into_iter()
            .find_map(|(call, n)| arg(i, call, n))
    };
    // The line the statement holding line `i` starts on: just after a line that ends one or
    // opens or closes a block, at most 8 lines back.
    let start = |i: usize| {
        let mut k = i;
        while k > 0 && i - k < 8 && !code(k - 1).trim_end().ends_with([';', '{', '}']) {
            k -= 1;
        }
        k
    };
    // The line the statement starting on line `i` ends on, by its `;`, at most 30 lines on.
    let end = |i: usize| {
        (i..(i + 30).min(lines.len()))
            .find(|&j| code(j).trim_end().ends_with(';'))
            .unwrap_or(i)
    };
    let mut out: Vec<(usize, &'static str)> = Vec::new();
    for i in 0..lines.len() {
        let line = code(i);
        // A literal mode with the owner's x bit: in `set_permissions`, named by the line its call
        // starts on, unless on a folder made just before; anywhere else, by its statement.
        if let Some(at) = line.find("from_mode(0o") {
            if owner_executes(&line[at + "from_mode(".len()..]) {
                let call = (i.saturating_sub(3)..=i).rev().find(|&k| {
                    arg(k, "set_permissions(", 1).is_some_and(|m| m.contains("from_mode(0o"))
                });
                match call {
                    Some(k) => {
                        let path = arg(k, "set_permissions(", 0).unwrap_or_default();
                        if !folder_made(lines, k, &path) {
                            out.push((k, "an executable mode"));
                        }
                    }
                    None => out.push((start(i), "an executable mode")),
                }
            }
        }
        // A file created with the x bit: a builder's `.mode` that is no `DirBuilder`'s.
        if let Some(at) = line.find(".mode(0o") {
            let dirs = (start(i)..=i).any(|k| lines[k].contains("DirBuilder"));
            if owner_executes(&line[at + ".mode(".len()..]) && !dirs {
                out.push((start(i), "a file opened with an executable mode"));
            }
        }
        // A `Permissions` given the x bit — a literal with it, or any mode computed — then set on a
        // path that is no folder made just before. (`set_mode` with two arguments is a
        // `RemoteFs`'s, a path and a mode.)
        if let Some(mode) = arg(i, ".set_mode(", 0).filter(|_| arg(i, ".set_mode(", 1).is_none()) {
            if !mode.starts_with("0o") || owner_executes(&mode) {
                let path =
                    (i..(i + 6).min(lines.len())).find_map(|j| arg(j, "set_permissions(", 0));
                if !path.is_some_and(|p| folder_made(lines, i, &p)) {
                    out.push((i, "a Permissions value given the x bit"));
                }
            }
        }
        // A path written here, then, after the statement that writes it, its mode changed (to
        // anything but a literal without the x bit) or the chmod command run on it with the x
        // bit.
        if let Some(path) = written(i) {
            let done = end(i);
            for j in done + 1..(done + 9).min(lines.len()) {
                let change = ["set_permissions(", "set_mode(", "chmod("]
                    .into_iter()
                    .find_map(|c| after(j, c));
                if let Some(change) = change {
                    if nth_arg(&change, 0).as_deref() == Some(path.as_str()) {
                        // The mode as this call gives it: a literal, or a value from elsewhere.
                        let given = nth_arg(&change, 1).unwrap_or_default();
                        let mode = given.find("0o").map(|m| &given[m..]);
                        if mode.is_none_or(owner_executes) {
                            out.push((j, "a mode change of a file just written"));
                        }
                        continue;
                    }
                }
                let chmod = ["\"chmod\"", "chmod ", "\"+x\""]
                    .iter()
                    .any(|c| code(j).contains(c));
                let near: String = (j..(j + 5).min(lines.len())).map(code).collect();
                if chmod && mentions(&near, &path) && chmod_sets_x(&near) {
                    out.push((j, "the chmod command on a file just written"));
                }
            }
        }
        // A stub `write_stub` placed, then written into again before the next item: the test
        // process holds a write descriptor on it once more, keeping its x bit.
        if let Some(stub) = arg(i, "write_stub(", 0) {
            for j in i + 1..(i + 40).min(lines.len()) {
                if code(j).starts_with('}') || starts_fn(code(j)) {
                    break;
                }
                let opened = arg(j, ".open(", 0).filter(|_| {
                    let opening: String = (start(j)..=j).map(code).collect();
                    [
                        "write(true)",
                        "append(true)",
                        "create(true)",
                        "truncate(true)",
                    ]
                    .iter()
                    .any(|w| opening.contains(w))
                });
                if written(j).or(opened).as_deref() == Some(stub.as_str()) {
                    out.push((j, "a write into a stub write_stub placed"));
                }
            }
        }
    }
    out.sort_by_key(|(k, _)| *k);
    out.dedup_by_key(|(k, _)| *k);
    out
}

/// Whether `line` starts a `fn`: its visibility (`pub`, `pub(…)`) and `async`, `const` or
/// `unsafe` before it aside.
fn starts_fn(line: &str) -> bool {
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("pub") {
        rest = match after.strip_prefix('(') {
            Some(scope) => scope.split_once(')').map_or(after, |(_, r)| r),
            None => after,
        }
        .trim_start();
    }
    while let Some(after) = ["async ", "const ", "unsafe "]
        .iter()
        .find_map(|k| rest.strip_prefix(k))
    {
        rest = after.trim_start();
    }
    rest.starts_with("fn ")
}

/// Whether a chmod command in `text` gives the x bit: `+x`, or a mode word with the owner's x bit
/// (`755`, `0700`; not `600`).
fn chmod_sets_x(text: &str) -> bool {
    text.contains("+x")
        || text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(owner_executes)
}

/// Whether `path` (without blanks) is named in `text` as a whole, not as a part of a longer name.
fn mentions(text: &str, path: &str) -> bool {
    let text: String = text.split_whitespace().collect();
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.match_indices(path).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        !part(before) && before != Some('.') && !part(text[at + path.len()..].chars().next())
    })
}

/// The statement starting on line `n` — up to the line that ends it with `;`, at most 8 lines —
/// without blanks: what a [`MODE_ALLOWED`] piece is looked for in.
fn statement(lines: &[&str], n: usize) -> String {
    let mut s = String::new();
    for line in &lines[n..(n + 8).min(lines.len())] {
        s.extend(line.split_whitespace());
        if line.trim_end().ends_with(';') {
            break;
        }
    }
    s
}

/// Whether the octal literal `s` starts with (`0o…`) has the owner's execute bit.
fn owner_executes(s: &str) -> bool {
    let digits: String = s
        .trim_start_matches("0o")
        .chars()
        .take_while(|c| c.is_digit(8))
        .collect();
    digits.len() >= 3 && digits.as_bytes()[digits.len() - 3] & 1 == 1
}

/// Argument `n` of a call, from the text just after its `(`: up to the comma or `)` at its own
/// depth, strings skipped, without blanks or a leading `&`.
fn nth_arg(s: &str, n: usize) -> Option<String> {
    let (mut depth, mut k, mut start, mut quoted) = (0usize, 0, 0, false);
    let mut chars = s.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth > 0 => depth -= 1,
            ',' | ')' if depth == 0 => {
                if k == n {
                    let arg: String = s[start..at].split_whitespace().collect();
                    return Some(arg.trim_start_matches('&').to_string());
                }
                if c == ')' {
                    return None;
                }
                k += 1;
                start = at + 1;
            }
            _ => {}
        }
    }
    None
}

/// Whether `path` was made a folder (`create_dir`, `create_dir_all`) in the 15 lines before `i`.
fn folder_made(lines: &[&str], i: usize, path: &str) -> bool {
    lines[i.saturating_sub(15)..i].iter().any(|l| {
        ["create_dir(", "create_dir_all("].into_iter().any(|c| {
            l.find(c)
                .and_then(|at| nth_arg(&l[at + c.len()..], 0))
                .is_some_and(|made| made == path)
        })
    })
}

/// What [`mode_offences`] tells, shape by shape: a few lines of test code each, `true` where the
/// guard must name a line; most shapes once on one line and once split as rustfmt splits them.
const GUARD_FIXTURES: &[(&str, bool, &str)] = &[
    (
        "write, then an executable mode",
        true,
        r##"std::fs::write(&p, "x").unwrap();
std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();"##,
    ),
    (
        "write, then an executable mode, split",
        true,
        r##"std::fs::write(
    &p,
    "x",
)
.unwrap();
std::fs::set_permissions(
    &p,
    std::fs::Permissions::from_mode(0o755),
)
.unwrap();"##,
    ),
    (
        "write, then a mode from a variable",
        true,
        r##"std::fs::write(&p, "x").unwrap();
std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)).unwrap();"##,
    ),
    (
        "an executable mode, nothing written before",
        true,
        r##"std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();"##,
    ),
    (
        "an executable mode, nothing written before, split",
        true,
        r##"std::fs::set_permissions(
    &p,
    std::fs::Permissions::from_mode(0o700),
)
.unwrap();"##,
    ),
    (
        "a file opened executable",
        true,
        r##"let f = std::fs::OpenOptions::new().write(true).create(true).mode(0o755).open(&p);"##,
    ),
    (
        "a file opened executable, split",
        true,
        r##"let f = std::fs::OpenOptions::new()
    .write(true)
    .create(true)
    .mode(0o755)
    .open(&p);"##,
    ),
    (
        "write, then the chmod command",
        true,
        r##"std::fs::write(&p, "x").unwrap();
Command::new("chmod").arg("+x").arg(&p).status().unwrap();"##,
    ),
    (
        "write, then the chmod command, split",
        true,
        r##"std::fs::write(&p, "x").unwrap();
Command::new("chmod")
    .arg("755")
    .arg(&p)
    .status()
    .unwrap();"##,
    ),
    (
        "write, then +x in a shell",
        true,
        r##"std::fs::write(&p, "x").unwrap();
let words = format!("chmod +x {}", p.display());
Command::new("sh").args(["-c", &words]).status().unwrap();"##,
    ),
    (
        "a stub written into again",
        true,
        r##"crate::testutil::write_stub(&p, "#!/bin/sh\n");
let other = 1;
std::fs::write(&p, "#!/bin/sh\necho again\n").unwrap();"##,
    ),
    (
        "a stub written into again, split",
        true,
        r##"write_stub(&p, "#!/bin/sh\n");
std::fs::write(
    &p,
    format!("#!/bin/sh\necho {n}\n"),
)
.unwrap();"##,
    ),
    (
        "a stub truncated by File::create",
        true,
        r##"write_stub(&p, "#!/bin/sh\n");
let mut f = std::fs::File::create(&p).unwrap();"##,
    ),
    (
        "a stub opened for writing again",
        true,
        r##"write_stub(&p, "#!/bin/sh\n");
let f = std::fs::OpenOptions::new()
    .append(true)
    .open(&p)
    .unwrap();"##,
    ),
    (
        "a Permissions value given the x bit",
        true,
        r##"let mut perms = std::fs::metadata(&p).unwrap().permissions();
perms.set_mode(0o755);
std::fs::set_permissions(&p, perms).unwrap();"##,
    ),
    (
        "a Permissions value given the x bit, split",
        true,
        r##"let mut perms = std::fs::metadata(&p).unwrap().permissions();
perms.set_mode(0o755);
std::fs::set_permissions(
    &p,
    perms,
)
.unwrap();"##,
    ),
    (
        "a folder made, then 0755",
        false,
        r##"std::fs::create_dir(&d).unwrap();
std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();"##,
    ),
    (
        "a folder made, then 0755, split",
        false,
        r##"std::fs::create_dir(&d).unwrap();
std::fs::set_permissions(
    &d,
    std::fs::Permissions::from_mode(0o755),
)
.unwrap();"##,
    ),
    (
        "a folder made, then a Permissions value with the x bit",
        false,
        r##"std::fs::create_dir_all(&d).unwrap();
let mut perms = std::fs::metadata(&d).unwrap().permissions();
perms.set_mode(0o700);
std::fs::set_permissions(&d, perms).unwrap();"##,
    ),
    (
        "a DirBuilder's mode",
        false,
        r##"std::fs::DirBuilder::new()
    .recursive(true)
    .mode(0o700)
    .create(&d)?;"##,
    ),
    (
        "write, then a mode without the x bit",
        false,
        r##"std::fs::write(&p, "x").unwrap();
std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();"##,
    ),
    (
        "write, then a mode without the x bit, split",
        false,
        r##"std::fs::write(&p, "x").unwrap();
std::fs::set_permissions(
    &p,
    std::fs::Permissions::from_mode(0o640),
)
.unwrap();"##,
    ),
    (
        "a stub, then another file written",
        false,
        r##"write_stub(&p, "#!/bin/sh\n");
std::fs::write(&q, "data").unwrap();"##,
    ),
    (
        "a stub written again through write_stub",
        false,
        r##"write_stub(&p, "#!/bin/sh\n");
write_stub(&p, "#!/bin/sh\necho again\n");"##,
    ),
    (
        "chmod in a comment",
        false,
        r##"std::fs::write(&p, "x").unwrap();
// no chmod +x on (p) here: write_stub places it"##,
    ),
    (
        "an executable Permissions made apart, then set",
        true,
        r##"let m = std::fs::Permissions::from_mode(0o755);
std::fs::set_permissions(&p, m).unwrap();"##,
    ),
    (
        "write, then the set_mode helper",
        true,
        r##"std::fs::write(&p, "x").unwrap();
set_mode(&p, 0o755);"##,
    ),
    (
        "write, then a chmod helper",
        true,
        r##"std::fs::write(&p, "x").unwrap();
chmod(&p, 0o755);"##,
    ),
    (
        "File::create, then a mode from a variable",
        true,
        r##"let mut f = std::fs::File::create(&p).unwrap();
std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)).unwrap();"##,
    ),
    (
        "a copy, then a mode from a variable on its destination",
        true,
        r##"std::fs::copy(&src, &p).unwrap();
std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)).unwrap();"##,
    ),
    (
        "a copy, then a mode on its source",
        false,
        r##"std::fs::copy(&p, &q).unwrap();
std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)).unwrap();"##,
    ),
    (
        "a long write, then a mode from a variable",
        true,
        r##"std::fs::write(
    &p,
    format!(
        "#!/bin/sh\n\
         a\n\
         b\n\
         c\n\
         d\n\
         e\n\
         f\n",
    ),
)
.unwrap();
std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)).unwrap();"##,
    ),
    (
        "/bin/chmod with \"+x\" after a write",
        true,
        r##"std::fs::write(&p, "x").unwrap();
Command::new("/bin/chmod").arg("+x").arg(&p).status().unwrap();"##,
    ),
    (
        "chmod +x on self.p after p is written",
        false,
        r##"std::fs::write(&p, "x").unwrap();
Command::new("chmod").arg("+x").arg(&self.p).status().unwrap();"##,
    ),
    (
        "chmod +x on longer names after p is written",
        false,
        r##"std::fs::write(&p, "x").unwrap();
Command::new("chmod").arg("+x").arg(&sp).arg(&p2).status().unwrap();"##,
    ),
    (
        "write, then chmod 600",
        false,
        r##"std::fs::write(&p, "x").unwrap();
Command::new("chmod").arg("600").arg(&p).status().unwrap();"##,
    ),
    (
        "a Permissions value given a computed mode",
        true,
        r##"let mut perms = std::fs::metadata(&p).unwrap().permissions();
perms.set_mode(perms.mode() | 0o111);
std::fs::set_permissions(&p, perms).unwrap();"##,
    ),
    (
        "a folder, then a Permissions value with the x bit, split",
        false,
        r##"std::fs::create_dir(&d).unwrap();
let mut perms = std::fs::metadata(&d).unwrap().permissions();
perms.set_mode(0o755);
std::fs::set_permissions(
    &d,
    perms,
)
.unwrap();"##,
    ),
    (
        "a remote's set_mode, a path and a mode",
        false,
        r##"fs.set_mode(&p, mode).unwrap();"##,
    ),
    (
        "a stub copied over",
        true,
        r##"write_stub(&p, "#!/bin/sh\n");
std::fs::copy(&src, &p).unwrap();"##,
    ),
    (
        "a stub opened read-only",
        false,
        r##"write_stub(&p, "#!/bin/sh\n");
let f = std::fs::OpenOptions::new()
    .read(true)
    .open(&p)
    .unwrap();"##,
    ),
    (
        "a stub, then a pub(super) fn writing the same name",
        false,
        r##"    write_stub(&p, "#!/bin/sh\n");
    }

    pub(super) fn other(p: &Path) {
        std::fs::write(&p, "data").unwrap();"##,
    ),
    (
        "a stub, then a pub(crate) async fn writing the same name",
        false,
        r##"    write_stub(&p, "#!/bin/sh\n");
    }

    pub(crate) async fn other(p: &Path) {
        std::fs::write(&p, "data").unwrap();"##,
    ),
    (
        "a stub, then a const unsafe fn writing the same name",
        false,
        r##"    write_stub(&p, "#!/bin/sh\n");
    }

    const unsafe fn other(p: &Path) {
        std::fs::write(&p, "data").unwrap();"##,
    ),
    (
        "a stub, then a block's end in column 0",
        false,
        r##"write_stub(&p, "#!/bin/sh\n");
}

macro_rules! again {
    () => {
        std::fs::write(&p, "data").unwrap()
    };
}"##,
    ),
    (
        "a stub, then a pub fn writing the same name",
        false,
        r##"    write_stub(&p, "#!/bin/sh\n");
    }

    pub fn other(p: &Path) {
        std::fs::write(&p, "data").unwrap();"##,
    ),
    (
        "a stub opened to write",
        true,
        r##"write_stub(&p, "#!/bin/sh\n");
let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();"##,
    ),
    (
        "a stub opened to create",
        true,
        r##"write_stub(&p, "#!/bin/sh\n");
let f = std::fs::OpenOptions::new().create(true).open(&p).unwrap();"##,
    ),
    (
        "a stub opened to truncate",
        true,
        r##"write_stub(&p, "#!/bin/sh\n");
let f = std::fs::OpenOptions::new().truncate(true).open(&p).unwrap();"##,
    ),
];

#[test]
fn the_guard_tells_each_shape() {
    let wrong: Vec<String> = GUARD_FIXTURES
        .iter()
        .filter_map(|(name, flagged, text)| {
            let lines: Vec<&str> = text.lines().collect();
            let got = mode_offences(&lines);
            (got.is_empty() == *flagged).then(|| format!("{name}: {got:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "told wrong:\n{}", wrong.join("\n"));
}

/// The local disk, posing as a server without `posix-rename@openssh.com`.
pub(crate) struct NoReplace(pub(crate) LocalFs);

impl RemoteFs for NoReplace {
    fn stat_opt(&mut self, p: &str) -> Result<Option<crate::remote::Stat>> {
        self.0.stat_opt(p)
    }
    fn lstat_opt(&mut self, p: &str) -> Result<Option<crate::remote::Stat>> {
        self.0.lstat_opt(p)
    }
    fn realpath(&mut self, p: &str) -> Result<String> {
        self.0.realpath(p)
    }
    fn read_head(&mut self, p: &str, max: usize) -> Result<Vec<u8>> {
        self.0.read_head(p, max)
    }
    fn list_dir(&mut self, p: &str) -> Result<Vec<String>> {
        self.0.list_dir(p)
    }
    fn list_entries(&mut self, p: &str) -> Result<Vec<crate::remote::Entry>> {
        self.0.list_entries(p)
    }
    fn read_to(
        &mut self,
        p: &str,
        out: &mut dyn std::io::Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        self.0.read_to(p, out, progress)
    }
    fn create_from(
        &mut self,
        local: &Path,
        p: &str,
        like: Option<crate::remote::Like>,
    ) -> std::result::Result<crate::remote::Uploaded, crate::remote::CreateError> {
        self.0.create_from(local, p, like)
    }
    fn set_mode(&mut self, p: &str, mode: u32) -> Result<()> {
        self.0.set_mode(p, mode)
    }
    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        self.0.rename_over(from, to)
    }
    fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
        self.0.link_new(from, to)
    }
    fn remove(&mut self, p: &str) -> Result<()> {
        self.0.remove(p)
    }
    fn can_replace(&self) -> bool {
        false
    }
}
