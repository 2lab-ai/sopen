//! A child that runs in a session of its own — no controlling terminal, the leader of its process
//! group, which a stop signals — or in this process's, started without a fork of this process
//! where a fork can kill it (F-git-kill).
//!
//! On macOS a `fork` of a process that has threads runs libSystem's fork handlers in the child,
//! and libnotify's (`_notify_fork_child`) waits for libnotify's one-time setup. When another
//! thread was inside that setup at the fork — the TUI's first `localtime_r`, for the clock on
//! its title row, registers for time-zone changes — the child waits for a thread it does not
//! have, traps (`_os_once_gate_corruption_abort`: a `brk` the kernel ends the process for, with
//! SIGKILL) and never reaches its exec: `git version · signal 9 · 0.0 s` on a TUI's start. A
//! `Command` with a `pre_exec` is always forked; so on macOS [`start`] uses `posix_spawn`, which
//! runs no fork handlers: `POSIX_SPAWN_SETSID` for the session, `POSIX_SPAWN_SETSIGDEF` and
//! `POSIX_SPAWN_SETSIGMASK` for the signals, `POSIX_SPAWN_CLOEXEC_DEFAULT` so that only the three
//! streams are handed on, and the program looked up on `PATH` as execvp does. Elsewhere it is
//! std's `Command` with a `pre_exec` (a fork, as before; the fork handler that traps is macOS's).

use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::process::Command;

pub use imp::Child;

/// What one of a child's standard streams is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    /// `/dev/null`.
    Null,
    /// A pipe to this process: the child's `stdin`, `stdout` or `stderr`.
    Piped,
    /// This process's own.
    Inherit,
    /// This descriptor of this process, open until the start returns (a `sopen B` child's log
    /// file, 16 §6: never a pipe).
    Fd(std::os::fd::RawFd),
}

/// A child's standard input, output and error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Streams {
    pub stdin: Stream,
    pub stdout: Stream,
    pub stderr: Stream,
}

/// The signals a stop sends, at their defaults in a child that runs in a session of its own: one
/// this process ignores would be ignored there too (an ignored signal is handed on across exec).
pub const STOP_SIGNALS: [libc::c_int; 4] =
    [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT];

/// Starts `cmd` with `streams`; with `own_session`, in a session of its own with
/// [`STOP_SIGNALS`] at their defaults. Of `cmd` only the program, the arguments and the
/// environment's changes are read: `env_clear`, `arg0` and the other `CommandExt` settings are not
/// (no caller uses them), and a directory is refused (`Unsupported`: git's commands take `-C`, and
/// macOS's call for one is newer than some of sopen's targets), as is a variable whose name holds
/// `=` (`InvalidInput`). The child starts with no signal blocked and, on macOS, with no descriptor
/// of this process but its three streams. `cmd` is used up: a start is never repeated on it. Like
/// std's, the child is never waited for or killed when it is dropped.
pub fn start(cmd: Command, streams: Streams, own_session: bool) -> io::Result<Child> {
    start_with(cmd, streams, own_session, None)
}

/// A pipe, both ends close-on-exec: `(read, write)`. Linux makes it so at once (`pipe2`). macOS
/// has no `pipe2`: `pipe` then `fcntl`, and a child that another thread starts in between with
/// std's `Command` (a fork: macOS's std hands such a child every descriptor not close-on-exec)
/// would inherit both ends. Acceptable: these pipes are made by the address child and the
/// tunnel alone, where no std `Command` start runs meanwhile — their children start through
/// [`start`], `posix_spawn` with `POSIX_SPAWN_CLOEXEC_DEFAULT`, which hands on no descriptor but
/// the three streams and the hold.
pub fn pipe() -> io::Result<(std::os::fd::OwnedFd, std::os::fd::OwnedFd)> {
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: pipe2(2) / pipe(2) into a two-element array.
    #[cfg(target_os = "linux")]
    let made = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    #[cfg(not(target_os = "linux"))]
    let made = unsafe { libc::pipe(fds.as_mut_ptr()) };
    if made != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the two descriptors just made, owned from here.
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    #[cfg(not(target_os = "linux"))]
    for fd in [&read, &write] {
        // SAFETY: fcntl(2) on a descriptor owned here.
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    #[cfg(target_os = "linux")]
    let _ = (read.as_raw_fd(), write.as_raw_fd());
    Ok((read, write))
}

/// [`start`], and `hold` (a descriptor of this process, open until the start returns) handed
/// on as the child's descriptor 3 — a pipe whose end the child watches (the tunnel's relays,
/// `origin::tunnel`: their guard kills its ssh once this process is gone).
pub fn start_with(
    cmd: Command,
    streams: Streams,
    own_session: bool,
    hold: Option<std::os::fd::RawFd>,
) -> io::Result<Child> {
    if let Some(dir) = cmd.get_current_dir() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "a child's directory ({}) is not set by sopen's start: pass the folder as an \
                 argument (git's -C)",
                dir.display()
            ),
        ));
    }
    if let Some((key, _)) = cmd.get_envs().find(|(k, _)| k.as_bytes().contains(&b'=')) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "an environment variable's name holds '=': {}",
                key.to_string_lossy()
            ),
        ));
    }
    // A copy above the three streams and 3 itself, so the move to 3 never meets its own number
    // (a `dup2` onto itself would keep close-on-exec set).
    let hold = match hold {
        // SAFETY: fcntl(2) on a descriptor the caller keeps open; the copy is owned here.
        Some(fd) => match unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) } {
            -1 => return Err(io::Error::last_os_error()),
            // SAFETY: a descriptor fcntl just made.
            copy => {
                Some(unsafe { <std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(copy) })
            }
        },
        None => None,
    };
    imp::start(cmd, streams, own_session, hold)
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Stream, Streams, STOP_SIGNALS};
    use std::cell::Cell;
    use std::ffi::{CStr, CString, OsStr, OsString};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus};
    use std::{io, ptr};

    /// `<sys/spawn.h>`'s; the `libc` crate has it for Linux only.
    const POSIX_SPAWN_SETSID: libc::c_int = 0x0400;

    extern "C" {
        /// `<spawn.h>` (macOS 10.7): `fd` is handed on as it is under
        /// `POSIX_SPAWN_CLOEXEC_DEFAULT`. Not in the `libc` crate.
        fn posix_spawn_file_actions_addinherit_np(
            actions: *mut libc::posix_spawn_file_actions_t,
            fd: libc::c_int,
        ) -> libc::c_int;
    }

    /// A child [`super::start`] started: what `std::process::Child` gives, from `posix_spawn`.
    #[derive(Debug)]
    pub struct Child {
        pid: libc::pid_t,
        /// Once reaped (`try_wait`, `wait`): its pid may be another process's from then on.
        status: Option<ExitStatus>,
        pub stdin: Option<ChildStdin>,
        pub stdout: Option<ChildStdout>,
        pub stderr: Option<ChildStderr>,
    }

    impl Child {
        pub fn id(&self) -> u32 {
            self.pid as u32
        }

        /// Its status once it has exited, reaping it; `None` while it runs.
        pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            if self.status.is_none() {
                self.reap(libc::WNOHANG)?;
            }
            Ok(self.status)
        }

        /// Waits for its exit (its input closed first, as std's), reaping it.
        pub fn wait(&mut self) -> io::Result<ExitStatus> {
            drop(self.stdin.take());
            loop {
                if let Some(status) = self.status {
                    return Ok(status);
                }
                self.reap(0)?;
            }
        }

        /// SIGKILL to it — only while it is not reaped, so its pid is still its own (a zombie's
        /// included); once reaped nothing is sent, as std's.
        pub fn kill(&mut self) -> io::Result<()> {
            if self.status.is_some() {
                return Ok(());
            }
            // SAFETY: a plain kill(2) on this child, not reaped yet.
            if unsafe { libc::kill(self.pid, libc::SIGKILL) } == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        fn reap(&mut self, options: libc::c_int) -> io::Result<()> {
            let mut raw = 0;
            loop {
                // SAFETY: waitpid on this child's own pid, not reaped yet.
                match unsafe { libc::waitpid(self.pid, &mut raw, options) } {
                    -1 => {
                        let e = io::Error::last_os_error();
                        if e.kind() != io::ErrorKind::Interrupted {
                            return Err(e);
                        }
                    }
                    0 => return Ok(()),
                    _ => {
                        self.status = Some(ExitStatus::from_raw(raw));
                        return Ok(());
                    }
                }
            }
        }
    }

    pub fn start(
        cmd: Command,
        streams: Streams,
        own_session: bool,
        hold: Option<OwnedFd>,
    ) -> io::Result<Child> {
        let env = environment(&cmd);
        let program = c_string(cmd.get_program())?;
        let args: Vec<CString> = cmd.get_args().map(c_string).collect::<io::Result<_>>()?;
        let envp: Vec<CString> = env
            .iter()
            .map(|(key, value)| {
                let mut pair = key.clone();
                pair.push("=");
                pair.push(value);
                c_string(&pair)
            })
            .collect::<io::Result<_>>()?;

        let mut actions = Actions::new()?;
        let mut kept: [Option<OwnedFd>; 3] = [None, None, None];
        let wanted = [streams.stdin, streams.stdout, streams.stderr];
        for (fd, stream) in wanted.into_iter().enumerate() {
            let fd = fd as libc::c_int;
            match stream {
                Stream::Inherit => actions.inherit(fd)?,
                Stream::Null => {
                    let flags = if fd == 0 {
                        libc::O_RDONLY
                    } else {
                        libc::O_WRONLY
                    };
                    actions.open(fd, c"/dev/null", flags)?;
                }
                Stream::Fd(from) => actions.dup2(from, fd)?,
                Stream::Piped => {
                    let (read, write) = pipe()?;
                    let (child, mine) = if fd == 0 {
                        (read, write)
                    } else {
                        (write, read)
                    };
                    actions.dup2(child.as_raw_fd(), fd)?;
                    // The child's end stays open until the spawn has duplicated it.
                    kept[fd as usize] = Some(mine);
                    actions.keep(child);
                }
            }
        }
        // The hold last: a stream given as descriptor 3 is read by its own action before this one
        // puts the hold there.
        if let Some(hold) = hold {
            actions.dup2(hold.as_raw_fd(), 3)?;
            actions.keep(hold);
        }
        // SIGPIPE at its default, as std's spawn sets it, and a stop's signals too in a session of
        // its own; nothing blocked, whatever the starting thread blocks (a blocked SIGTERM would
        // keep git from cleaning up after a stop).
        let mut defaults = SigSet::empty();
        defaults.add(libc::SIGPIPE);
        if own_session {
            for signal in STOP_SIGNALS {
                defaults.add(signal);
            }
        }
        let mut flags = libc::POSIX_SPAWN_SETSIGDEF
            | libc::POSIX_SPAWN_SETSIGMASK
            | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
        if own_session {
            flags |= POSIX_SPAWN_SETSID;
        }
        let attr = Attr::new(flags, &defaults, &SigSet::empty())?;

        let spawned = Cell::new(0);
        let spawn = |path: &CStr, argv: &[&CStr]| -> libc::c_int {
            let mut argv: Vec<*mut libc::c_char> =
                argv.iter().map(|a| a.as_ptr() as *mut _).collect();
            argv.push(ptr::null_mut());
            let mut envp: Vec<*mut libc::c_char> =
                envp.iter().map(|e| e.as_ptr() as *mut _).collect();
            envp.push(ptr::null_mut());
            let mut pid: libc::pid_t = 0;
            // SAFETY: every pointer is to a live, NUL-ended C string or array this call outlives;
            // the actions and attributes are initialised.
            let ret = unsafe {
                libc::posix_spawn(
                    &mut pid,
                    path.as_ptr(),
                    actions.as_ptr(),
                    attr.as_ptr(),
                    argv.as_ptr(),
                    envp.as_ptr(),
                )
            };
            if ret == 0 {
                spawned.set(pid);
            }
            ret
        };
        // As execvp: a file that is not a program runs under `/bin/sh`, its path the script.
        let run = |path: &CStr| -> libc::c_int {
            let mut argv: Vec<&CStr> = vec![&program];
            argv.extend(args.iter().map(CString::as_c_str));
            match spawn(path, &argv) {
                libc::ENOEXEC => {
                    let mut sh: Vec<&CStr> = vec![c"sh", path];
                    sh.extend(args.iter().map(CString::as_c_str));
                    spawn(c"/bin/sh", &sh)
                }
                ret => ret,
            }
        };
        // A name with a `/` is that file; else each `PATH` entry in turn, as execvp: past one with
        // nothing to run there the next, and "permission denied" at the end when one was not ours
        // to run.
        let ret = if program.as_bytes().contains(&b'/') {
            run(&program)
        } else {
            let mut denied = false;
            let mut ret = libc::ENOENT;
            for path in candidates(cmd.get_program(), &env)? {
                match run(&path) {
                    0 => {
                        ret = 0;
                        break;
                    }
                    libc::EACCES => denied = true,
                    libc::ENOENT | libc::ENOTDIR | libc::ELOOP | libc::ENAMETOOLONG => {}
                    e => {
                        ret = e;
                        break;
                    }
                }
            }
            if ret == libc::ENOENT && denied {
                libc::EACCES
            } else {
                ret
            }
        };
        if ret != 0 {
            return Err(io::Error::from_raw_os_error(ret));
        }
        let [stdin, stdout, stderr] = kept;
        Ok(Child {
            pid: spawned.get(),
            status: None,
            stdin: stdin.map(ChildStdin::from),
            stdout: stdout.map(ChildStdout::from),
            stderr: stderr.map(ChildStderr::from),
        })
    }

    /// This process's environment with `cmd`'s changes.
    fn environment(cmd: &Command) -> Vec<(OsString, OsString)> {
        let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        for (key, value) in cmd.get_envs() {
            env.retain(|(k, _)| k != key);
            if let Some(value) = value {
                env.push((key.to_os_string(), value.to_os_string()));
            }
        }
        env
    }

    /// Each directory of the child's `PATH` (`/usr/bin:/bin` without one, as execvp; an empty
    /// entry is the current directory) joined with `program`.
    fn candidates(program: &OsStr, env: &[(OsString, OsString)]) -> io::Result<Vec<CString>> {
        let path = env
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.as_bytes().to_vec())
            .unwrap_or_else(|| b"/usr/bin:/bin".to_vec());
        let mut found = Vec::new();
        for dir in path.split(|&b| b == b':') {
            let mut full = if dir.is_empty() {
                b".".to_vec()
            } else {
                dir.to_vec()
            };
            full.push(b'/');
            full.extend_from_slice(program.as_bytes());
            found.push(c_string(OsStr::from_bytes(&full))?);
        }
        Ok(found)
    }

    fn c_string(s: &OsStr) -> io::Result<CString> {
        CString::new(s.as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("a NUL byte in {}", s.to_string_lossy()),
            )
        })
    }

    /// A pipe whose ends are both above the standard descriptors and closed at an exec: with this
    /// process's 0 or 1 closed a new end could be one of them, and the file actions that set the
    /// child's streams up would replace it before its own turn.
    fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
        let mut fds = [0; 2];
        // SAFETY: pipe(2) with two out-ints.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both are new descriptors of this process, owned from here on.
        let ends = unsafe { [OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])] };
        let [read, write] = ends.map(|fd| {
            // SAFETY: fcntl(2) on a descriptor this process owns; the copy is owned from here on,
            // and the original closes when `fd` drops.
            let moved = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) };
            if moved == -1 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: as above.
            Ok(unsafe { OwnedFd::from_raw_fd(moved) })
        });
        Ok((read?, write?))
    }

    /// A `sigset_t`.
    struct SigSet(libc::sigset_t);

    impl SigSet {
        fn empty() -> SigSet {
            let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
            // SAFETY: sigemptyset initialises the set.
            unsafe {
                libc::sigemptyset(set.as_mut_ptr());
                SigSet(set.assume_init())
            }
        }

        fn add(&mut self, signal: libc::c_int) {
            // SAFETY: an initialised set; a valid signal.
            unsafe { libc::sigaddset(&mut self.0, signal) };
        }
    }

    /// `posix_spawn_file_actions_t`, destroyed when dropped, with the descriptors it names kept
    /// open until then.
    struct Actions {
        raw: libc::posix_spawn_file_actions_t,
        kept: Vec<OwnedFd>,
    }

    impl Actions {
        fn new() -> io::Result<Actions> {
            let mut raw: libc::posix_spawn_file_actions_t = ptr::null_mut();
            // SAFETY: initialises `raw`.
            check(unsafe { libc::posix_spawn_file_actions_init(&mut raw) })?;
            Ok(Actions {
                raw,
                kept: Vec::new(),
            })
        }

        fn open(&mut self, fd: libc::c_int, path: &CStr, flags: libc::c_int) -> io::Result<()> {
            // SAFETY: an initialised actions object; the path is a static C string.
            check(unsafe {
                libc::posix_spawn_file_actions_addopen(&mut self.raw, fd, path.as_ptr(), flags, 0)
            })
        }

        fn dup2(&mut self, from: libc::c_int, to: libc::c_int) -> io::Result<()> {
            // SAFETY: an initialised actions object; `from` is kept open until the spawn.
            check(unsafe { libc::posix_spawn_file_actions_adddup2(&mut self.raw, from, to) })
        }

        fn inherit(&mut self, fd: libc::c_int) -> io::Result<()> {
            // SAFETY: an initialised actions object.
            check(unsafe { posix_spawn_file_actions_addinherit_np(&mut self.raw, fd) })
        }

        fn keep(&mut self, fd: OwnedFd) {
            self.kept.push(fd);
        }

        fn as_ptr(&self) -> *const libc::posix_spawn_file_actions_t {
            &self.raw
        }
    }

    impl Drop for Actions {
        fn drop(&mut self) {
            // SAFETY: initialised in `new`, destroyed once.
            unsafe { libc::posix_spawn_file_actions_destroy(&mut self.raw) };
        }
    }

    /// `posix_spawnattr_t`, destroyed when dropped.
    struct Attr(libc::posix_spawnattr_t);

    impl Attr {
        /// With `flags`, the signals at their defaults, and the child's mask.
        fn new(flags: libc::c_int, defaults: &SigSet, mask: &SigSet) -> io::Result<Attr> {
            let mut raw: libc::posix_spawnattr_t = ptr::null_mut();
            // SAFETY: initialises `raw`.
            check(unsafe { libc::posix_spawnattr_init(&mut raw) })?;
            let mut attr = Attr(raw);
            // SAFETY: an initialised attributes object and sets; every flag fits a c_short.
            unsafe {
                check(libc::posix_spawnattr_setsigdefault(
                    &mut attr.0,
                    &defaults.0,
                ))?;
                check(libc::posix_spawnattr_setsigmask(&mut attr.0, &mask.0))?;
                check(libc::posix_spawnattr_setflags(
                    &mut attr.0,
                    flags as libc::c_short,
                ))?;
            }
            Ok(attr)
        }

        fn as_ptr(&self) -> *const libc::posix_spawnattr_t {
            &self.0
        }
    }

    impl Drop for Attr {
        fn drop(&mut self) {
            // SAFETY: initialised in `new`, destroyed once.
            unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
        }
    }

    fn check(ret: libc::c_int) -> io::Result<()> {
        match ret {
            0 => Ok(()),
            e => Err(io::Error::from_raw_os_error(e)),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::{Stream, Streams, STOP_SIGNALS};
    use std::io;
    use std::process::{Command, Stdio};

    /// std's, as before this module: the fork handler that traps is macOS's.
    pub type Child = std::process::Child;

    pub fn start(
        mut cmd: Command,
        streams: Streams,
        own_session: bool,
        hold: Option<std::os::fd::OwnedFd>,
    ) -> io::Result<Child> {
        use std::os::fd::AsRawFd as _;
        use std::os::unix::process::CommandExt as _;
        let held = hold.as_ref().map(|fd| fd.as_raw_fd());
        let stdio = |s: Stream| -> io::Result<Stdio> {
            Ok(match s {
                Stream::Null => Stdio::null(),
                Stream::Piped => Stdio::piped(),
                Stream::Inherit => Stdio::inherit(),
                // SAFETY: the caller keeps `fd` open until this start returns; a copy of it is
                // what the child gets.
                Stream::Fd(fd) => Stdio::from(
                    unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?,
                ),
            })
        };
        cmd.stdin(stdio(streams.stdin)?)
            .stdout(stdio(streams.stdout)?)
            .stderr(stdio(streams.stderr)?);
        // SAFETY: sigemptyset, pthread_sigmask, setsid and signal are async-signal-safe, as
        // `pre_exec` requires.
        unsafe {
            cmd.pre_exec(move || {
                // The hold as descriptor 3 (a number above 3, so `dup2` clears close-on-exec).
                if let Some(fd) = held {
                    if libc::dup2(fd, 3) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                }
                // Nothing blocked, whatever the starting thread blocks.
                let mut none = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
                libc::sigemptyset(none.as_mut_ptr());
                libc::pthread_sigmask(libc::SIG_SETMASK, none.as_ptr(), std::ptr::null_mut());
                if own_session {
                    if libc::setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    for signal in STOP_SIGNALS {
                        libc::signal(signal, libc::SIG_DFL);
                    }
                }
                Ok(())
            });
        }
        let child = cmd.spawn();
        drop(hold);
        child
    }
}

#[cfg(test)]
mod tests;
