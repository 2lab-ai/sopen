//! The start of sopen's ssh master for a host ([`ensure_master`], spec §4), and the terminal it
//! may ask on (F-ssh-tty).
//!
//! When `ssh -O check` finds no master, `ssh -f -N` starts one. That ssh may ask — a password, a
//! key's passphrase, a host key it does not know yet — and it asks on `/dev/tty`, not on its
//! standard streams; so may what it starts (a jump host's ssh, a `ProxyCommand`). In a shell that
//! is plain ssh's question. Once `sopen --tui` has held the terminal (raw mode and the alternate
//! screen; `gui::term` latches it, [`latch_terminal`]) a question would be drawn over the cells and
//! its answer read against the TUI's own input — or, while a window the TUI switched to has the
//! screen, asked on a terminal nobody looks at. So from then on, for the rest of the process (the
//! latch is never let go), the master's start never asks: `-o BatchMode=yes`,
//! `SSH_ASKPASS_REQUIRE=never` (as the remote switch's ssh, 10 §7.3 T29) and a session of its own
//! ([`own_session`]), so neither ssh nor anything it starts has a terminal to ask on — BatchMode
//! does not reach a jump host. A host key it would have asked about is refused: BatchMode takes
//! away the question, never the check (sopen sets no host-key option; the owner's
//! `StrictHostKeyChecking` decides as for plain ssh). Its refusal is the connect's error with
//! ssh's last line, and what to do where ssh would have asked ([`Unasked`]); from a worker's
//! thread, whose caller may not show that error, it is kept for the TUI's status row as well
//! ([`take_refusals`]). What ssh says on a start that works (a host key added) goes to sopen's
//! standard error, held and printed once the terminal is let go.
//!
//! Before the latch a start asks as plain ssh does: the TUI's own start (`sopen --tui host:path`)
//! connects before it takes the terminal, and a window's run asks on its terminal.

use super::{connection_args_for, SshConfig, SAID_WAIT};
use anyhow::{bail, Context, Result};
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;

/// This process's latch ([`latch_terminal`]).
static GUARD: Guard = Guard::new();

/// The refusals kept for the TUI's status row ([`take_refusals`]).
static REFUSALS: Refusals = Refusals::new();

/// `sopen --tui` takes the terminal on this thread (from before raw mode comes on): from now on,
/// in this process, no master's start asks.
pub fn latch_terminal() {
    GUARD.latch();
}

/// Whether a TUI has held the terminal in this process (the latch): any ssh sopen starts from
/// then on is kept off it (git's remote commands, `git::runner`).
pub(crate) fn terminal_latched() -> bool {
    GUARD.latched().is_some()
}

/// The refusals of master's starts that could not ask, on other threads than the terminal's, as
/// the status row says them — the latest [`REFUSALS_KEPT`], oldest first, each once; taken.
pub fn take_refusals() -> Vec<String> {
    REFUSALS.take()
}

/// `cmd` runs in a session of its own: no controlling terminal, so neither it nor anything it
/// starts can open `/dev/tty`; the signals a stop sends at their defaults (an ignored one would be
/// handed on across exec), as `git::runner` starts its commands.
pub(crate) fn own_session(cmd: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: setsid and signal are async-signal-safe, as `pre_exec` requires.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT] {
                libc::signal(signal, libc::SIG_DFL);
            }
            Ok(())
        });
    }
}

/// The latch: the thread of the TUI that first held the terminal, kept for good.
struct Guard(OnceLock<ThreadId>);

impl Guard {
    const fn new() -> Guard {
        Guard(OnceLock::new())
    }

    /// The terminal is the TUI's (this thread's) from now on, for good.
    fn latch(&self) {
        self.0.get_or_init(|| std::thread::current().id());
    }

    /// The TUI's thread, once it has held the terminal; a start then never asks.
    fn latched(&self) -> Option<ThreadId> {
        self.0.get().copied()
    }
}

/// How many refusals the status row keeps: the latest, each once.
const REFUSALS_KEPT: usize = 4;

/// Refusals for the status row ([`take_refusals`]).
struct Refusals(Mutex<VecDeque<String>>);

impl Refusals {
    const fn new() -> Refusals {
        Refusals(Mutex::new(VecDeque::new()))
    }

    /// `row` kept, unless it is already; the oldest goes past [`REFUSALS_KEPT`].
    fn keep(&self, row: String) {
        let mut kept = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if kept.contains(&row) {
            return;
        }
        kept.push_back(row);
        while kept.len() > REFUSALS_KEPT {
            kept.pop_front();
        }
    }

    fn take(&self) -> Vec<String> {
        let mut kept = self.0.lock().unwrap_or_else(|p| p.into_inner());
        kept.drain(..).collect()
    }
}

/// Attaches to sopen's master for `dest`, or starts it — once the TUI has held the terminal, one
/// that never asks (the module's header).
pub(super) fn ensure_master(dest: &str, config: &SshConfig) -> Result<()> {
    let ssh = OsStr::new("ssh");
    ensure_master_on(&GUARD, &REFUSALS, ssh, dest, config, &mut std::io::stderr())
}

/// [`ensure_master`] on `guard`'s latch, a refusal from another thread than the TUI's kept in
/// `refusals` — the terminal's own thread (the remote switch's browser made again) says its
/// errors itself — with `ssh` the program to run (tests: a stand-in) and `passed_on` where what
/// ssh said on a start that never asked and worked goes (sopen's standard error).
fn ensure_master_on(
    guard: &Guard,
    refusals: &Refusals,
    ssh: &OsStr,
    dest: &str,
    config: &SshConfig,
    passed_on: &mut dyn std::io::Write,
) -> Result<()> {
    if master_alive(ssh, dest, config) {
        crate::debug!("ssh master for {dest} is running; reusing it");
        return Ok(());
    }
    match guard.latched() {
        None => start_asking(ssh, dest, config),
        Some(tui) => {
            let started = start_unasked(ssh, dest, config, passed_on);
            let elsewhere = std::thread::current().id() != tui;
            if let (true, Err(e)) = (elsewhere, &started) {
                if let Some(unasked) = e.downcast_ref::<Unasked>() {
                    refusals.keep(unasked.row());
                }
            }
            started
        }
    }
}

/// `ssh -O check`: sopen's master for `dest` is running. It asks nothing.
fn master_alive(ssh: &OsStr, dest: &str, config: &SshConfig) -> bool {
    Command::new(ssh)
        .arg("-S")
        .arg(&config.control_path)
        .args(["-O", "check", dest])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// What the master's start adds once it never asks.
const UNASKED: [&str; 2] = ["-o", "BatchMode=yes"];

/// `ssh <the master's options> [UNASKED] -f -N <dest>`, logged.
fn master_command(ssh: &OsStr, dest: &str, config: &SshConfig, unasked: bool) -> Command {
    let mut cmd = Command::new(ssh);
    cmd.args(connection_args_for(config));
    if unasked {
        cmd.args(UNASKED);
    }
    cmd.args(["-f", "-N", dest]).stdout(Stdio::null());
    crate::debug!(
        "{}",
        crate::render_command(
            cmd.get_program(),
            &cmd.get_args().map(|a| a.to_os_string()).collect::<Vec<_>>()
        )
    );
    cmd
}

/// A start that may ask: its input and its standard error are the terminal's, and its questions
/// (on `/dev/tty`) are plain ssh's.
fn start_asking(ssh: &OsStr, dest: &str, config: &SshConfig) -> Result<()> {
    let mut cmd = master_command(ssh, dest, config, false);
    let status = cmd.status().context("cannot run ssh")?;
    if !status.success() {
        bail!("ssh could not connect to {dest} ({status})");
    }
    Ok(())
}

/// A start that never asks (the module's header): what ssh says read on a thread of its own
/// (`listen`) — a refusal's words, or a notice passed on to `passed_on`.
fn start_unasked(
    ssh: &OsStr,
    dest: &str,
    config: &SshConfig,
    passed_on: &mut dyn std::io::Write,
) -> Result<()> {
    let mut cmd = master_command(ssh, dest, config, true);
    cmd.env("SSH_ASKPASS_REQUIRE", "never")
        .stdin(Stdio::null())
        .stderr(Stdio::piped());
    own_session(&mut cmd);
    let mut child = cmd.spawn().context("cannot run ssh")?;
    let listening = child.stderr.take().and_then(super::listen);
    let status = child.wait().context("cannot wait for ssh")?;
    // What ssh left behind (a process of its own) may hold the pipe: read for a bounded time.
    let said = (listening.as_ref())
        .map(|l| l.heard_by(SAID_WAIT).bytes())
        .unwrap_or_default();
    if status.success() {
        let _ = passed_on.write_all(&said);
        return Ok(());
    }
    Err(Unasked::new(dest, status, &String::from_utf8_lossy(&said)).into())
}

/// What to do where ssh would have asked, after the host: the status row's (98 cells of text in a
/// 100-column terminal) holds it for a destination of 30 characters.
const ELSEWHERE: &str = "ssh cannot ask here — open it with sopen in another shell first";

/// The refusal of a master's start that never asked: the last line ssh said that it would have
/// asked about ([`would_have_asked`]: a jump host's among them), else its last line, else its
/// exit; with what to do where it would have asked.
#[derive(Debug)]
struct Unasked {
    dest: String,
    why: Option<String>,
    status: ExitStatus,
    asked: bool,
}

impl Unasked {
    /// From what ssh `said` on its standard error and its exit.
    fn new(dest: &str, status: ExitStatus, said: &str) -> Unasked {
        let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
        // Any line, not only the last: a jump host's refusal comes before the main ssh's own
        // `Connection closed …`.
        let asking = lines.iter().rev().find(|l| would_have_asked(l));
        let why = (asking.or(lines.last()))
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .map(|l| without_host(&l, dest).to_string());
        // A host key that changed is refused by plain ssh as well: nothing to answer elsewhere.
        let changed = said.contains("REMOTE HOST IDENTIFICATION HAS CHANGED");
        let asked = !changed && asking.is_some();
        Unasked {
            dest: dest.to_string(),
            why,
            status,
            asked,
        }
    }

    /// The status row's form: the host once, what to do before ssh's words (the row cuts its
    /// end), else ssh's line as it is.
    fn row(&self) -> String {
        let dest = &self.dest;
        match &self.why {
            Some(why) if self.asked => format!("{dest}: {ELSEWHERE} · {why}"),
            Some(why) if why.contains(dest.as_str()) => why.clone(),
            Some(why) => format!("{dest}: {why}"),
            None => format!("ssh could not connect to {dest} ({})", self.status),
        }
    }
}

/// `line` without ssh's own leading `<user@host>: ` when it names `dest`'s host (`me@box:
/// Permission denied …`), so a refusal names the host once.
fn without_host<'a>(line: &'a str, dest: &str) -> &'a str {
    let host = dest.rsplit('@').next().unwrap_or(dest);
    match line.split_once(": ") {
        Some((head, rest))
            if !head.contains(char::is_whitespace)
                && (head == dest || head == host || head.ends_with(&format!("@{host}"))) =>
        {
            rest
        }
        _ => line,
    }
}

/// Whether a line ssh said is a refusal it would have asked about: the server's `Permission
/// denied` (a password, a key's passphrase), a host key it does not know, a passphrase.
fn would_have_asked(line: &str) -> bool {
    line.contains("Permission denied")
        || line.contains("Host key verification failed")
        || line.to_ascii_lowercase().contains("passphrase")
}

impl std::fmt::Display for Unasked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let dest = &self.dest;
        match &self.why {
            Some(why) if self.asked => write!(
                f,
                "ssh could not connect to {dest}: {why} — ssh cannot ask for a password, a \
                 passphrase or a host key once sopen's TUI has had this terminal; open it with \
                 sopen in another shell first"
            ),
            Some(why) => write!(f, "ssh could not connect to {dest}: {why}"),
            None => write!(f, "ssh could not connect to {dest} ({})", self.status),
        }
    }
}

impl std::error::Error for Unasked {}

/// The status row's line for a connect's error `e` when a master's start that could not ask
/// refused it ([`Unasked`]: what to do before ssh's words, as [`take_refusals`] keeps it); `None`
/// for any other error. For a caller that says the error itself ([`crate::remote::refused_line`]:
/// a listing's or a git command's reconnect refused while a window has the screen,
/// F-window-refusal), whose status row cuts its end.
pub(crate) fn refusal_row(e: &anyhow::Error) -> Option<String> {
    (e.chain())
        .find_map(|c| c.downcast_ref::<Unasked>())
        .map(Unasked::row)
}

/// Tests elsewhere (the browser's): the error a master's start that never asked returns when ssh
/// said `said` on its standard error and exited 255 — [`Unasked`] itself, as [`ensure_master`]
/// returns it.
#[cfg(test)]
pub(crate) fn unasked_refusal(dest: &str, said: &str) -> anyhow::Error {
    use std::os::unix::process::ExitStatusExt as _;
    Unasked::new(dest, ExitStatus::from_raw(255 << 8), said).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// A stand-in `ssh` in `dir` that records each call's words (`calls`, a line each). `-O
    /// check` finds no master. The master's start records `SSH_ASKPASS_REQUIRE` (`askpass`) and
    /// what it kept of the terminal (`session`, `testutil::record_session`); then under
    /// `BatchMode=yes` it runs `batch` (shell words) and refuses as ssh does — a notice, then its
    /// last line on its stderr, exit 255; without it, it is where ssh would ask on `/dev/tty`: it
    /// marks `asked` and exits 255, never touching a terminal.
    fn stand_in(dir: &Path, batch: &str) -> PathBuf {
        let ssh = dir.join("ssh");
        let d = dir.display();
        let session = crate::testutil::record_session(&dir.join("session"));
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> {d}/calls\n\
                 for a in \"$@\"; do dest=$a; done\n\
                 case \" $* \" in\n\
                 *' -O check '*) exit 255 ;;\n\
                 *' -f -N '*)\n\
                 printf '%s\\n' \"${{SSH_ASKPASS_REQUIRE-unset}}\" > {d}/askpass\n\
                 {session}\n\
                 case \" $* \" in\n\
                 *' BatchMode=yes '*)\n\
                 {batch}\n\
                 echo 'Warning: a notice before the refusal' >&2\n\
                 echo \"$dest: Permission denied (publickey,password).\" >&2\n\
                 exit 255 ;;\n\
                 esac\n\
                 : > {d}/asked\n\
                 exit 255 ;;\n\
                 esac\n\
                 exit 1\n"
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Started once while Linux may still call it busy (ETXTBSY), so the calls under test
        // start it at once.
        crate::testutil::run_fresh(Command::new(&ssh).arg("warm"));
        ssh
    }

    fn config(dir: &Path) -> SshConfig {
        SshConfig {
            control_path: dir.join("cm"),
            connect_timeout_set: false,
        }
    }

    /// A master's start for `dest` on `guard`, its refusals kept in `refusals` (`ssh`, a
    /// stand-in in `dir`).
    fn start(guard: &Guard, refusals: &Refusals, ssh: &Path, dest: &str, dir: &Path) -> Result<()> {
        let config = config(dir);
        ensure_master_on(
            guard,
            refusals,
            ssh.as_os_str(),
            dest,
            &config,
            &mut Vec::new(),
        )
    }

    /// A master's start for `dest` once a TUI has held the terminal, on its thread (`ssh`, a
    /// stand-in in `dir`): what ssh said on a start that worked goes to `passed`.
    fn held(ssh: &Path, dest: &str, dir: &Path, passed: &mut Vec<u8>) -> Result<()> {
        let guard = Guard::new();
        guard.latch();
        let (refusals, config) = (Refusals::new(), config(dir));
        ensure_master_on(&guard, &refusals, ssh.as_os_str(), dest, &config, passed)
    }

    /// A master's start for `dest` in a process whose terminal no TUI has held.
    fn free(ssh: &Path, dest: &str, dir: &Path) -> Result<()> {
        start(&Guard::new(), &Refusals::new(), ssh, dest, dir)
    }

    /// The words of the stand-in's last call (the master's start).
    fn last_call(dir: &Path) -> String {
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        calls.lines().last().unwrap().to_string()
    }

    /// Whether the stand-in's master's start ran in a session of its own, with no controlling
    /// terminal (`testutil::own_session`; the test on a terminal: `testutil::rerun_on_a_terminal`).
    fn own_session(dir: &Path) -> bool {
        crate::testutil::own_session(&dir.join("session"))
    }

    /// F-ssh-tty: once `sopen --tui` has held the terminal, the master's start never asks — ssh
    /// would ask on `/dev/tty`, over the cells, its answer read against the TUI's input. It runs
    /// with `-o BatchMode=yes` and `SSH_ASKPASS_REQUIRE=never` (as the remote switch's ssh, 10
    /// §7.3 T29), no host-key option of sopen's own, in a session of its own — no controlling
    /// terminal, so nothing it starts (a jump host's ssh, a `ProxyCommand`, which BatchMode does
    /// not reach) can open `/dev/tty` either — and its refusal says ssh's last line.
    #[test]
    fn a_master_started_once_the_tui_held_the_terminal_never_asks() {
        if crate::testutil::rerun_on_a_terminal("remote::sftp::master::tests::a_master_started_once_the_tui_held_the_terminal_never_asks") {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let ssh = stand_in(tmp.path(), ":");
        let err = held(&ssh, "box", tmp.path(), &mut Vec::new()).expect_err("it refuses");
        assert!(!tmp.path().join("asked").exists(), "ssh was left to ask");
        let call = last_call(tmp.path());
        assert!(
            call.contains("-o BatchMode=yes") && call.ends_with("-f -N box"),
            "{call}"
        );
        let askpass = std::fs::read_to_string(tmp.path().join("askpass")).unwrap();
        assert_eq!(askpass.trim(), "never");
        assert!(own_session(tmp.path()), "ssh kept sopen's terminal");
        for weaker in [
            "StrictHostKeyChecking",
            "UserKnownHostsFile",
            "GlobalKnownHostsFile",
            "CheckHostIP",
            "VerifyHostKeyDNS",
        ] {
            assert!(!call.contains(weaker), "{weaker} in {call}");
        }
        let err = format!("{err:#}");
        assert!(
            err.starts_with(
                "ssh could not connect to box: Permission denied (publickey,password)."
            ),
            "{err}"
        );
        assert!(!err.contains("Warning"), "ssh's last line only: {err}");
        assert!(err.contains("ssh cannot ask for a password"), "{err}");
    }

    /// The refusal as the TUI's status row says it: the host once, that ssh cannot ask there
    /// and what to do, then ssh's words — what to do inside a 100-column row (98 cells of text)
    /// for a destination of 30 characters; ssh's exit when it said nothing.
    #[test]
    fn the_status_row_says_what_to_do_before_sshs_words() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = "deploy@build-server-17.example";
        assert_eq!(dest.chars().count(), 30);
        let ssh = stand_in(tmp.path(), ":");
        let err = held(&ssh, dest, tmp.path(), &mut Vec::new()).expect_err("it refuses");
        let row = err.downcast_ref::<Unasked>().expect("unasked").row();
        let todo =
            format!("{dest}: ssh cannot ask here — open it with sopen in another shell first");
        assert_eq!(
            row,
            format!("{todo} · Permission denied (publickey,password).")
        );
        assert!(todo.chars().count() <= 98, "{}", todo.chars().count());
        assert_eq!(row.matches(dest).count(), 1, "the host once: {row}");
        let tmp = tempfile::tempdir().unwrap();
        let ssh = stand_in(tmp.path(), "exit 255");
        let err = held(&ssh, "box", tmp.path(), &mut Vec::new()).expect_err("it refuses");
        let row = err.downcast_ref::<Unasked>().expect("unasked").row();
        assert_eq!(row, "ssh could not connect to box (exit status: 255)");
    }

    /// F-window-refusal: a connect's error that a master's start which could not ask refused has
    /// that refusal's row for a caller's status row (`refusal_row`) — under a context too — and so
    /// has the browser tests' stand-in of it (`unasked_refusal`); any other error has none.
    #[test]
    fn a_refused_connects_error_has_the_refusals_row() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = stand_in(tmp.path(), ":");
        let err = held(&ssh, "box", tmp.path(), &mut Vec::new()).expect_err("it refuses");
        let row = err.downcast_ref::<Unasked>().expect("unasked").row();
        assert!(row.starts_with("box: ssh cannot ask here"), "{row}");
        assert_eq!(refusal_row(&err), Some(row.clone()));
        let wrapped = err.context("cannot open box");
        assert_eq!(refusal_row(&wrapped), Some(row.clone()));
        let stand_in = unasked_refusal("box", "box: Permission denied (publickey,password).");
        assert_eq!(refusal_row(&stand_in), Some(row));
        let other = anyhow::anyhow!("cannot start sftp on box: Session open refused by peer");
        assert_eq!(refusal_row(&other), None);
    }

    /// F5: only a refusal ssh would have asked about — the server's `Permission denied`, a host
    /// key it does not know (`Host key verification failed`), a key's passphrase — says to open
    /// the host elsewhere; anything else (no route, a host key that changed: plain ssh refuses
    /// that too) is ssh's line as it is, the host named once.
    #[test]
    fn only_a_refusal_ssh_would_have_asked_about_says_to_open_it_elsewhere() {
        let changed = "echo '@@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@@' >&2; \
                       echo 'Host key verification failed.' >&2; exit 255";
        let cases = [
            (
                // A jump host's refusal, then the main ssh's own line: the jump host's is the one
                // ssh would have asked about.
                "echo 'me@jump: Permission denied (publickey,password).' >&2; \
                 echo 'Connection closed by UNKNOWN port 65535' >&2; exit 255",
                "box: ssh cannot ask here — open it with sopen in another shell first · me@jump: \
                 Permission denied (publickey,password).",
            ),
            (
                // ssh's own `user@host: ` goes: the row names the host once.
                "echo 'me@box: Permission denied (publickey).' >&2; exit 255",
                "box: ssh cannot ask here — open it with sopen in another shell first · Permission \
                 denied (publickey).",
            ),
            (
                "echo 'Host key verification failed.' >&2; exit 255",
                "box: ssh cannot ask here — open it with sopen in another shell first · Host key \
                 verification failed.",
            ),
            (
                "echo 'Load key \"/k\": incorrect passphrase supplied to decrypt private key' >&2; \
                 exit 255",
                "box: ssh cannot ask here — open it with sopen in another shell first · Load key \
                 \"/k\": incorrect passphrase supplied to decrypt private key",
            ),
            (
                "echo 'ssh: connect to host box port 22: Connection refused' >&2; exit 255",
                "ssh: connect to host box port 22: Connection refused",
            ),
            (
                "echo 'kex_exchange_identification: Connection closed by remote host' >&2; \
                 exit 255",
                "box: kex_exchange_identification: Connection closed by remote host",
            ),
            (changed, "box: Host key verification failed."),
        ];
        for (batch, row) in cases {
            let tmp = tempfile::tempdir().unwrap();
            let ssh = stand_in(tmp.path(), batch);
            let err = held(&ssh, "box", tmp.path(), &mut Vec::new()).expect_err("it refuses");
            let unasked = err.downcast_ref::<Unasked>().expect("unasked");
            assert_eq!(unasked.row(), row, "{batch}");
            let full = format!("{err:#}");
            let elsewhere = row.contains("open it with sopen");
            assert_eq!(full.contains("open it with sopen"), elsewhere, "{full}");
        }
    }

    /// What ssh said while the terminal was held, on a start that worked (a host key added under
    /// `StrictHostKeyChecking accept-new`), is passed on to sopen's standard error — held, and
    /// printed once the terminal is let go — not lost; its last `SAID_MAX` bytes, as a refusal's.
    #[test]
    fn a_master_started_while_held_passes_on_what_ssh_said() {
        let added = "Warning: Permanently added 'box' (ED25519) to the list of known hosts.";
        let run = |before: &str| {
            let tmp = tempfile::tempdir().unwrap();
            let words = format!("{before}echo \"{added}\" >&2; exit 0");
            let ssh = stand_in(tmp.path(), &words);
            let mut passed = Vec::new();
            held(&ssh, "box", tmp.path(), &mut passed).expect("the stand-in's master starts");
            String::from_utf8(passed).unwrap()
        };
        assert_eq!(run(""), format!("{added}\n"));
        // Past the bound: its end is kept.
        let long = run("head -c 10000 /dev/zero | tr '\\0' x >&2; echo >&2; ");
        assert_eq!(long.len(), super::super::SAID_MAX, "bounded");
        assert!(
            long.ends_with(&format!("x\n{added}\n")),
            "its end: {long:?}"
        );
    }

    /// In a process whose terminal no TUI has held (a window's run, the TUI's own start before
    /// it takes the terminal) the master's start asks as plain ssh does: nothing added to its
    /// words, `SSH_ASKPASS_REQUIRE` as it was, sopen's own session.
    #[test]
    fn a_master_started_with_the_terminal_free_asks_as_plain_ssh() {
        if crate::testutil::rerun_on_a_terminal("remote::sftp::master::tests::a_master_started_with_the_terminal_free_asks_as_plain_ssh") {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let ssh = stand_in(tmp.path(), ":");
        let err = free(&ssh, "box", tmp.path()).expect_err("it refuses");
        assert!(tmp.path().join("asked").exists(), "ssh could ask");
        let call = last_call(tmp.path());
        assert!(!call.contains("BatchMode"), "{call}");
        let askpass = std::fs::read_to_string(tmp.path().join("askpass")).unwrap();
        // As sopen's own: a runner that exports one hands it on, and sopen adds nothing.
        let own = std::env::var_os("SSH_ASKPASS_REQUIRE")
            .map_or_else(|| "unset".to_string(), |v| v.to_string_lossy().into_owned());
        assert_eq!(askpass.trim_end_matches('\n'), own);
        assert!(!own_session(tmp.path()), "a session of its own");
        assert_eq!(
            format!("{err:#}"),
            "ssh could not connect to box (exit status: 255)"
        );
    }

    /// What ssh leaves behind holding its standard error (a process it started) never holds
    /// the refusal up: it is read once ssh has exited, for a bounded time.
    #[test]
    fn a_refusal_is_said_without_waiting_for_what_ssh_left_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let pid = tmp.path().join("pid");
        let batch = format!("sleep 30 & echo $! > {}", pid.display());
        let ssh = stand_in(tmp.path(), &batch);
        let started = Instant::now();
        let err = held(&ssh, "box", tmp.path(), &mut Vec::new()).expect_err("it refuses");
        let took = started.elapsed();
        if let Ok(pid) = std::fs::read_to_string(&pid) {
            if let Ok(pid) = pid.trim().parse::<libc::pid_t>() {
                // SAFETY: a signal to the stand-in's own child, by the pid it wrote.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
        assert!(took < Duration::from_secs(10), "held up for {took:?}");
        assert!(
            format!("{err:#}").contains("Permission denied (publickey,password)."),
            "{err:#}"
        );
    }

    /// The latch: before a TUI holds the terminal a start asks; once it has, no start asks again
    /// in the process — nothing lets it go, so a window the TUI switched to (the terminal let go
    /// meanwhile) gets the refusal rather than a question on a terminal nobody looks at.
    #[test]
    fn once_the_tui_has_held_the_terminal_no_start_asks_again() {
        if crate::testutil::rerun_on_a_terminal(
            "remote::sftp::master::tests::once_the_tui_has_held_the_terminal_no_start_asks_again",
        ) {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let ssh = stand_in(tmp.path(), ":");
        let (guard, refusals) = (Guard::new(), Refusals::new());
        start(&guard, &refusals, &ssh, "box", tmp.path()).expect_err("it refuses");
        assert!(
            tmp.path().join("asked").exists(),
            "before the latch it asks"
        );
        std::fs::remove_file(tmp.path().join("asked")).unwrap();
        guard.latch();
        for _ in 0..2 {
            start(&guard, &refusals, &ssh, "box", tmp.path()).expect_err("it refuses");
            assert!(!tmp.path().join("asked").exists(), "asked after the latch");
            assert!(last_call(tmp.path()).contains("-o BatchMode=yes"));
            assert!(own_session(tmp.path()), "ssh kept sopen's terminal");
        }
    }

    /// F7: a refusal on a worker's thread is kept for the TUI's status row (its caller may not
    /// show it); one on the terminal's own thread is not — that caller says its errors itself.
    #[test]
    fn a_refusal_on_a_worker_is_kept_for_the_status_row_not_the_terminals() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = stand_in(tmp.path(), ":");
        let (guard, refusals) = (Guard::new(), Refusals::new());
        guard.latch();
        let err = start(&guard, &refusals, &ssh, "box", tmp.path()).expect_err("it refuses");
        let row = err.downcast_ref::<Unasked>().expect("unasked").row();
        assert_eq!(
            refusals.take(),
            Vec::<String>::new(),
            "the terminal's thread"
        );
        std::thread::scope(|s| {
            let worker = s.spawn(|| start(&guard, &refusals, &ssh, "box", tmp.path()));
            worker.join().unwrap().expect_err("it refuses");
        });
        assert_eq!(refusals.take(), [row], "a worker's");
        assert!(refusals.take().is_empty(), "taken once");
    }

    /// F3: two hosts' refusals are both kept for the status row, each once, the latest
    /// `REFUSALS_KEPT`.
    #[test]
    fn refusals_are_kept_each_once_the_latest_few() {
        let refusals = Refusals::new();
        for row in ["a: refused", "b: refused", "a: refused"] {
            refusals.keep(row.to_string());
        }
        assert_eq!(refusals.take(), ["a: refused", "b: refused"]);
        for n in 0..REFUSALS_KEPT + 2 {
            refusals.keep(format!("{n}: refused"));
        }
        let kept = refusals.take();
        assert_eq!(kept.len(), REFUSALS_KEPT);
        assert_eq!(
            kept.last().unwrap(),
            &format!("{}: refused", REFUSALS_KEPT + 1)
        );
    }
}
