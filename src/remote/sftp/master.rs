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
//! ([`crate::spawn`]), so neither ssh nor anything it starts has a terminal to ask on — BatchMode
//! does not reach a jump host. A host key it would have asked about is refused: BatchMode takes
//! away the question, never the check (sopen sets no host-key option; the owner's
//! `StrictHostKeyChecking` decides as for plain ssh). Its refusal is the connect's error with
//! ssh's last line, and what to do where ssh would have asked ([`Unasked`]); from a worker's
//! thread, whose caller may not show that error, it is kept for the TUI's status row as well
//! ([`take_refusals`]). What ssh says on a start that works (a host key added) goes to sopen's
//! standard error, held and printed once the terminal is let go.
//!
//! Before the latch a start asks as plain ssh does: the TUI's own start (`sopen --tui host:path`)
//! connects before it takes the terminal, and a window's run asks on its terminal — until its
//! browser keeps the host's link ([`quiet`], 19 §2): from then on only a listing a key asked for
//! may ([`asking`]).
//!
//! The check, the stop and the start of a master are one step under a lock file beside its socket
//! ([`lock`]): two starts at once would both succeed, and the one that lost the path would stay, a
//! process with a connection of its own that nothing ends. Every run here but a start that asks
//! has a time limit, its whole group killed at it ([`bounded`]).

use super::{connection_args_for, link_lost, SshConfig, SAID_WAIT};
use crate::cache::Locked;
use crate::spawn::{Stream, Streams};
use anyhow::{anyhow, bail, Context, Result};
use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::fd::{AsRawFd as _, RawFd};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

/// How long `ssh -G` and `ssh -O`, which ask this machine alone, may take the link (19 §2), and
/// how long a connect somebody waits for: a machine under load may be slow to start either.
pub(crate) const LINK_LIMIT: Duration = Duration::from_secs(5);
pub(super) const LOCAL_LIMIT: Duration = Duration::from_secs(30);

/// How long a start that never asks may take: `ConnectTimeout=15` covers the way to the banner,
/// and silence after it took 30 s (19 §2).
const START_LIMIT: Duration = Duration::from_secs(35);

/// How long the lock is waited for: past what a holder that never asks may take (a check, a stop
/// and a start), so what holds it longer has somebody at its prompt.
const LOCK_LIMIT: Duration = Duration::from_secs(50);

/// This process's latch ([`latch_terminal`]).
static GUARD: Guard = Guard::new();

/// The refusals kept for the TUI's status row ([`take_refusals`]).
static REFUSALS: Refusals = Refusals::new();

/// `sopen --tui` takes the terminal on this thread (from before raw mode comes on): from now on,
/// in this process, no master's start asks.
pub fn latch_terminal() {
    GUARD.latch();
}

/// A browser keeps a host's link in this process (19 §2): from now on a master's start asks only
/// for a listing that a key asked for ([`asking`]), whoever started the browser.
pub(crate) fn quiet() {
    GUARD.quiet.store(true, Ordering::SeqCst);
}

thread_local! {
    /// This thread lists what a key asked for ([`asking`]).
    static ASKING: Cell<bool> = const { Cell::new(false) };
}

/// `f`, a connect for a listing the person in front of it asked for with a key: it may ask as
/// before the link was kept ([`quiet`]) — not once a TUI has held the terminal.
pub(crate) fn asking<T>(f: impl FnOnce() -> T) -> T {
    let before = ASKING.replace(true);
    let got = f();
    ASKING.set(before);
    got
}

/// Whether an ssh sopen starts is kept off the terminal (git's remote commands, `git::runner`):
/// once a TUI has held it (the latch), or a browser keeps a host's link ([`quiet`]).
pub(crate) fn terminal_latched() -> bool {
    !GUARD.may_ask()
}

/// The refusals of master's starts that could not ask, on other threads than the terminal's, as
/// the status row says them — the latest [`REFUSALS_KEPT`], oldest first, each once; taken.
pub fn take_refusals() -> Vec<String> {
    REFUSALS.take()
}

/// The latch: the thread of the TUI that first held the terminal, and whether a browser keeps a
/// host's link, both kept for good.
struct Guard {
    tui: OnceLock<ThreadId>,
    quiet: AtomicBool,
}

impl Guard {
    const fn new() -> Guard {
        Guard {
            tui: OnceLock::new(),
            quiet: AtomicBool::new(false),
        }
    }

    /// The terminal is the TUI's (this thread's) from now on, for good.
    fn latch(&self) {
        self.tui.get_or_init(|| std::thread::current().id());
    }

    /// The TUI's thread, once it has held the terminal; a start then never asks.
    fn latched(&self) -> Option<ThreadId> {
        self.tui.get().copied()
    }

    /// Whether a start on this thread may ask.
    fn may_ask(&self) -> bool {
        self.latched().is_none() && (!self.quiet.load(Ordering::SeqCst) || ASKING.get())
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

/// Attaches to sopen's master for `dest`, or starts it — one that never asks once the TUI has
/// held the terminal or a link is kept (the module's header).
pub(super) fn ensure_master(dest: &str, config: &SshConfig) -> Result<()> {
    let ssh = OsStr::new("ssh");
    ensure_master_on(&GUARD, &REFUSALS, ssh, dest, config, &mut std::io::stderr())
}

/// [`ensure_master`] on `guard`'s latch, a refusal from another thread than the TUI's kept in
/// `refusals`, unless a link is — the terminal's own thread (the remote switch's browser made again) says its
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
    // Free as a rule. Held, by a start or by the link of another sopen (or not to be had: said
    // below), a master that is there is used all the same.
    let mut held = match config.master_only {
        true => None,
        false => lock(dest, config, Duration::ZERO, false).unwrap_or_default(),
    };
    if running(ssh, dest, config, LOCAL_LIMIT).is_some() {
        crate::debug!("ssh master for {dest} is running; reusing it");
        return Ok(());
    }
    // `--from-origin` (16 §6): the session's master or nothing — never a start of its own.
    if config.master_only {
        return Err(super::session_ended(dest));
    }
    let asks = guard.may_ask();
    if held.is_none() {
        held = lock(dest, config, LOCK_LIMIT, asks)?;
        if held.is_none() && !asks {
            return Err(busy(dest));
        }
        // That other one may have started it.
        if running(ssh, dest, config, LOCAL_LIMIT).is_some() {
            return Ok(());
        }
    }
    if asks {
        // Without the lock when whoever holds it is at a prompt of its own: the person here is
        // asked as well, as before there was a lock.
        return start_asking(ssh, dest, config);
    }
    let started = start_unasked(ssh, dest, config, passed_on, held.as_ref());
    drop(held);
    let started = started.map_err(|e| with_reason(ssh, dest, config, e));
    let elsewhere = (guard.latched()).is_some_and(|tui| std::thread::current().id() != tui);
    // Where a link is kept, its own line on the status row says it (19 §3).
    let said = guard.quiet.load(Ordering::SeqCst);
    if let (true, false, Err(e)) = (elsewhere, said, &started) {
        if let Some(unasked) = e.downcast_ref::<Unasked>() {
            refusals.keep(unasked.row());
        }
    }
    started
}

/// What [`renew`] made of the master at a host's control path.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Renewed {
    /// A new one, the one there before told to let go of the path.
    Started,
    /// None: another start has put a master there meanwhile.
    Another,
}

/// A new master in place of `seen`, the one that was looked through and gave no session (`None`:
/// there was none) — one step under the lock (19 §2), and one that never asks. The old one is
/// told to stop listening, which leaves its sessions alone, another run's too; never to exit.
/// `Another`: the path is no longer `seen`'s.
pub(crate) fn renew(dest: &str, config: &SshConfig, seen: Option<u32>) -> Result<Renewed> {
    renew_on(OsStr::new("ssh"), dest, config, seen)
}

fn renew_on(ssh: &OsStr, dest: &str, config: &SshConfig, seen: Option<u32>) -> Result<Renewed> {
    let held = lock(dest, config, LOCK_LIMIT, false)?.ok_or_else(|| busy(dest))?;
    match running(ssh, dest, config, LINK_LIMIT) {
        Some(pid) if Some(pid) != seen => return Ok(Renewed::Another),
        Some(_) => {
            let _ = control(ssh, dest, config, "stop", LINK_LIMIT);
        }
        None => {}
    }
    let started = start_unasked(ssh, dest, config, &mut std::io::sink(), Some(&held));
    drop(held);
    match started {
        Ok(()) => Ok(Renewed::Started),
        Err(e) => Err(with_reason(ssh, dest, config, e)),
    }
}

fn busy(dest: &str) -> anyhow::Error {
    anyhow!("another sopen is connecting to {dest}")
}

/// The lock the check, the stop and the start of a master hold, on a file beside the control
/// socket (close-on-exec, and unlocked as it is dropped: no master keeps it; a start that never
/// asks holds it too, [`start_unasked`]). `None` once `limit`
/// has passed; a wait of over a second is said to the person at the terminal (`asks`: it is
/// theirs).
fn lock(dest: &str, config: &SshConfig, limit: Duration, asks: bool) -> Result<Option<Locked>> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut name = std::ffi::OsString::from("lock-");
    name.push(config.control_path.file_name().unwrap_or_default());
    let path = config.control_path.with_file_name(name);
    let began = Instant::now();
    let mut said = !asks;
    loop {
        let file = (std::fs::OpenOptions::new().write(true).create(true))
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path);
        let held = file.and_then(Locked::try_take);
        let held = held.with_context(|| format!("cannot lock {}", path.display()))?;
        if held.is_some() || began.elapsed() >= limit {
            return Ok(held);
        }
        if !said && began.elapsed() > Duration::from_secs(1) {
            said = true;
            eprintln!("sopen: another sopen is connecting to {dest}; waiting for it");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The master on `config`'s control path, by its pid: `ssh -O check` asks the local process alone,
/// so one whose link is dead is there until its keepalive ends it. 0: it did not say its pid.
pub(crate) fn running(ssh: &OsStr, dest: &str, config: &SshConfig, limit: Duration) -> Option<u32> {
    let ran = control(ssh, dest, config, "check", limit).filter(|ran| ran.status.success())?;
    let said = String::from_utf8_lossy(&ran.said);
    let pid = said.split_once("pid=").and_then(|(_, rest)| {
        let digits = rest.find(|c: char| !c.is_ascii_digit());
        rest[..digits.unwrap_or(rest.len())].parse().ok()
    });
    Some(pid.unwrap_or(0))
}

/// `ssh -O <word>` to the master on `config`'s control path; `None`: not run, or over `limit`.
fn control(
    ssh: &OsStr,
    dest: &str,
    config: &SshConfig,
    word: &str,
    limit: Duration,
) -> Option<Ran> {
    let mut cmd = Command::new(ssh);
    cmd.arg("-S").arg(&config.control_path);
    cmd.args(["-O", word, dest]);
    bounded(cmd, limit, Stream::Null).ok()?
}

/// How a run of [`bounded`] ended, and what it wrote.
pub(super) struct Ran {
    pub(super) status: ExitStatus,
    /// Its standard output, whole, where it was piped.
    pub(super) out: Vec<u8>,
    /// The last of its standard error.
    pub(super) said: Vec<u8>,
}

/// `cmd` to its end, in a session of its own — no terminal to ask on — and with no input, its
/// output `out`; `None` when it has not ended within `limit`: its whole group is killed then, and
/// it is reaped.
pub(super) fn bounded(cmd: Command, limit: Duration, out: Stream) -> std::io::Result<Option<Ran>> {
    bounded_with(cmd, limit, out, None)
}

/// [`bounded`], `hold` handed on to `cmd` ([`crate::spawn::start_with`]).
fn bounded_with(
    cmd: Command,
    limit: Duration,
    out: Stream,
    hold: Option<RawFd>,
) -> std::io::Result<Option<Ran>> {
    let streams = Streams {
        stdin: Stream::Null,
        stdout: out,
        stderr: Stream::Piped,
    };
    let mut child = crate::spawn::start_with(cmd, streams, true, hold)?;
    let listening = child.stderr.take().and_then(super::listen);
    let out = child.stdout.take().map(|mut stdout| {
        let (tx, all) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = std::io::Read::read_to_end(&mut stdout, &mut out);
            let _ = tx.send(out);
        });
        all
    });
    let until = Instant::now() + limit;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            None => {
                // SAFETY: a kill(2) of the group this child leads: it is not reaped yet, so its
                // pid is still its own.
                unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
        }
    };
    // What ssh left behind (a process of its own) may hold a pipe: read for a bounded time.
    let said = (listening.as_ref())
        .map(|l| l.heard_by(SAID_WAIT).bytes())
        .unwrap_or_default();
    let out = out.and_then(|all| all.recv_timeout(SAID_WAIT).ok());
    Ok(Some(Ran {
        status,
        out: out.unwrap_or_default(),
        said,
    }))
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

/// A start that never asks (the module's header), [`START_LIMIT`] at most: a refusal has ssh's
/// words, a notice on one that works goes to `passed_on`. It holds the lock `held` itself: in a
/// session of its own, it goes on when this sopen quits or is killed, and one opened meanwhile
/// would start a second master, which loses the path and stays connected. ssh closes what it
/// inherits, so a shell around it holds the lock, until ssh has failed or gone to the background.
fn start_unasked(
    ssh: &OsStr,
    dest: &str,
    config: &SshConfig,
    passed_on: &mut dyn std::io::Write,
    held: Option<&Locked>,
) -> Result<()> {
    let start = master_command(ssh, dest, config, true);
    let mut cmd = Command::new("/bin/sh");
    // A last command alone would take the shell's place.
    cmd.args(["-c", "\"$@\"; exit $?", "sh"])
        .arg(start.get_program())
        .args(start.get_args())
        .env("SSH_ASKPASS_REQUIRE", "never");
    let hold = held.map(|lock| lock.as_raw_fd());
    let ran = bounded_with(cmd, START_LIMIT, Stream::Null, hold).context("cannot run ssh")?;
    let Some(ran) = ran else {
        return Err(link_lost(format!(
            "ssh could not connect to {dest} in {}s",
            START_LIMIT.as_secs()
        )));
    };
    if ran.status.success() {
        let _ = passed_on.write_all(&ran.said);
        return Ok(());
    }
    Err(Unasked::new(dest, ran.status, &String::from_utf8_lossy(&ran.said)).into())
}

/// The refusal `e` of a start that never asked, with its reason where ssh gave none: under
/// `ControlPersist` ssh drops what a jump host's ssh says, and a password, an unknown key and a
/// closed port alike are `Connection closed by UNKNOWN port 65535`. One more run without a control
/// socket says why; it runs the sftp subsystem on no input, so one that connects ends at once.
fn with_reason(ssh: &OsStr, dest: &str, config: &SshConfig, e: anyhow::Error) -> anyhow::Error {
    if !e
        .downcast_ref::<Unasked>()
        .is_some_and(Unasked::says_nothing)
    {
        return e;
    }
    let mut cmd = Command::new(ssh);
    cmd.args(["-S", "none", "-o", "ControlPersist=no"]);
    cmd.args(["-o", "RemoteCommand=none"]).args(UNASKED);
    if !config.connect_timeout_set {
        cmd.args(super::CONNECT_TIMEOUT);
    }
    cmd.args(["-T", "-s", dest, "--", "sftp"]);
    cmd.env("SSH_ASKPASS_REQUIRE", "never");
    match bounded(cmd, START_LIMIT, Stream::Null) {
        Ok(Some(ran)) if !ran.status.success() => {
            Unasked::new(dest, ran.status, &String::from_utf8_lossy(&ran.said)).into()
        }
        _ => e,
    }
}

/// What to do where ssh would have asked, after the host: the status row's (98 cells of text in a
/// 100-column terminal) holds it for a destination of 30 characters.
const ELSEWHERE: &str = "ssh cannot ask here — open it with sopen in another shell first";

/// The end of the line ssh says when its way through a jump host closed, whatever closed it.
const CLOSED: &str = "UNKNOWN port 65535";

/// The refusal of a master's start that never asked: the last line ssh said that it would have
/// asked about ([`would_have_asked`]: a jump host's among them), else its last line that tells
/// anything ([`CLOSED`] does not), else its exit; with what to do where it would have asked.
#[derive(Debug)]
struct Unasked {
    dest: String,
    why: Option<String>,
    status: ExitStatus,
    asked: bool,
    /// The host's key is not the one it had: refused by plain ssh as well.
    changed: bool,
}

impl Unasked {
    /// From what ssh `said` on its standard error and its exit.
    fn new(dest: &str, status: ExitStatus, said: &str) -> Unasked {
        let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
        // Any line, not only the last: a jump host's refusal, where ssh passes it on
        // ([`with_reason`]), comes before the main ssh's own `Connection closed …`.
        let asking = lines.iter().rev().find(|l| would_have_asked(l));
        let tells = lines.iter().rev().find(|l| !l.trim_end().ends_with(CLOSED));
        let why = (asking.or(tells).or(lines.last()))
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
            changed,
        }
    }

    /// ssh said only that its way to the host closed, not why ([`with_reason`]).
    fn says_nothing(&self) -> bool {
        let closed = (self.why.as_deref()).is_some_and(|w| w.ends_with(CLOSED));
        closed && !self.asked && !self.changed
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
                 passphrase or a host key from here; open it with sopen in another shell first"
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

/// What the status row says of a connect's error `e` that no more tries mend: ssh would have asked
/// for something, or the host's key has changed (19 §2, `NeedsLogin`).
pub(crate) fn needs_login(e: &anyhow::Error) -> Option<String> {
    (e.chain())
        .find_map(|c| c.downcast_ref::<Unasked>())
        .filter(|u| u.asked || u.changed)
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

    /// A stand-in `ssh` in `dir` that records each call's words (`calls`, a line each). `-O
    /// check` finds no master. A run with no control socket says what the test's `reason` prints.
    /// The master's start records `SSH_ASKPASS_REQUIRE` (`askpass`) and
    /// what it kept of the terminal (`session`); then under
    /// `BatchMode=yes` it runs `batch` (shell words) and refuses as ssh does — a notice, then its
    /// last line on its stderr, exit 255; without it, it is where ssh would ask on `/dev/tty`: it
    /// marks `asked` and exits 255, never touching a terminal.
    fn stand_in(dir: &Path, batch: &str) -> PathBuf {
        let ssh = dir.join("ssh");
        let d = dir.display();
        // Its process group, its terminal, its parent and that one's terminal, and the terminal of
        // the one above ([`own_session`]); `ps`'s `tty` is `??` on macOS, `?` on Linux for none.
        let session = format!(
            "of() {{ ps -o $1= -p $2 | tr -d ' '; }}; echo $(of pgid $$) $(of tty $$) $PPID \
             $(of tty $PPID) $(of tty $(of ppid $PPID)) > {d}/session"
        );
        crate::testutil::write_stub(
            &ssh,
            format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> {d}/calls\n\
                 for a in \"$@\"; do dest=$a; done\n\
                 case \" $* \" in\n\
                 *' -O check '*) exit 255 ;;\n\
                 *' -S none '*) . {d}/reason >&2; exit 255 ;;\n\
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
        );
        ssh
    }

    fn config(dir: &Path) -> SshConfig {
        SshConfig {
            control_path: dir.join("cm"),
            connect_timeout_set: false,
            remote_command: None,
            request_tty: "auto".to_string(),
            master_only: false,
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
    /// terminal: led by the shell around it ([`start_unasked`]), whose parent, the test on a
    /// terminal (`testutil::rerun_on_a_terminal`), has one. `false`: in the test's, on its
    /// terminal, as plain ssh. Anything between the two fails.
    fn own_session(dir: &Path) -> bool {
        let said = std::fs::read_to_string(dir.join("session")).unwrap();
        let words: Vec<&str> = said.split_whitespace().collect();
        let [group, tty, parent, parents_tty, above] = words[..] else {
            panic!("a session's record: {said:?}");
        };
        let none = |t: &str| t == "??" || t == "?";
        match (none(tty), none(parents_tty)) {
            (true, true) if group == parent && !none(above) => true,
            (false, false) if tty == parents_tty => false,
            _ => panic!("neither a session of its own nor the test's: {said}"),
        }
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

    /// 19 §2: behind a jump host the start says only that its way closed; one more run without a
    /// control socket says why — a refusal ssh would have asked about (a password, a key it does
    /// not know) needs the person, a closed port does not. A host's own changed key does too, and
    /// takes no second run.
    #[test]
    fn nc_a_jump_hosts_reason_is_told_by_a_second_run() {
        let closed = "Connection closed by UNKNOWN port 65535";
        let start = format!("echo '{closed}' >&2; exit 255");
        let todo = "ssh cannot ask here — open it with sopen in another shell first";
        let cases = [
            (
                "me@jump: Permission denied (publickey,password).",
                format!("box: {todo} · me@jump: Permission denied (publickey,password)."),
                true,
            ),
            (
                "Host key verification failed.",
                format!("box: {todo} · Host key verification failed."),
                true,
            ),
            (
                "ssh: connect to host jump port 22: Connection refused",
                "box: ssh: connect to host jump port 22: Connection refused".to_string(),
                false,
            ),
        ];
        for (reason, row, login) in cases {
            let tmp = tempfile::tempdir().unwrap();
            let ssh = stand_in(tmp.path(), &start);
            let says = format!("echo '{reason}'; echo '{closed}'\n");
            std::fs::write(tmp.path().join("reason"), says).unwrap();
            let err = held(&ssh, "box", tmp.path(), &mut Vec::new()).expect_err("it refuses");
            assert_eq!(refusal_row(&err).as_deref(), Some(row.as_str()));
            assert_eq!(needs_login(&err), login.then_some(row));
            let call = last_call(tmp.path());
            assert!(call.starts_with("-S none -o ControlPersist=no"), "{call}");
            assert!(call.contains("-o BatchMode=yes") && call.ends_with("-T -s box -- sftp"));
        }
        let tmp = tempfile::tempdir().unwrap();
        let changed = "echo '@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @' >&2; \
                       echo 'Host key verification failed.' >&2; exit 255";
        let ssh = stand_in(tmp.path(), changed);
        let err = held(&ssh, "box", tmp.path(), &mut Vec::new()).expect_err("it refuses");
        let row = "box: Host key verification failed.".to_string();
        assert_eq!(needs_login(&err), Some(row));
        assert!(
            last_call(tmp.path()).ends_with("-f -N box"),
            "no second run"
        );
    }

    /// 19 §2: once a browser keeps the host's link no start asks, in a session of its own, though
    /// no TUI held the terminal — but one for a listing a key asked for, which asks as today;
    /// after the TUI's latch not even that.
    #[test]
    fn nc_a_kept_link_asks_only_for_a_key_that_lists() {
        if crate::testutil::rerun_on_a_terminal(
            "remote::sftp::master::tests::nc_a_kept_link_asks_only_for_a_key_that_lists",
        ) {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let ssh = stand_in(tmp.path(), ":");
        let (guard, refusals) = (Guard::new(), Refusals::new());
        let asked = || std::fs::remove_file(tmp.path().join("asked")).is_ok();
        guard.quiet.store(true, Ordering::SeqCst);
        start(&guard, &refusals, &ssh, "box", tmp.path()).expect_err("it refuses");
        assert!(!asked() && own_session(tmp.path()), "asked by itself");
        asking(|| start(&guard, &refusals, &ssh, "box", tmp.path())).expect_err("it refuses");
        assert!(asked(), "a key's listing asks");
        start(&guard, &refusals, &ssh, "box", tmp.path()).expect_err("it refuses");
        assert!(!asked(), "asked by itself, after a key's");
        guard.latch();
        asking(|| start(&guard, &refusals, &ssh, "box", tmp.path())).expect_err("it refuses");
        assert!(!asked(), "asked over the TUI");
        std::thread::scope(|s| {
            let worker = s.spawn(|| start(&guard, &refusals, &ssh, "box", tmp.path()));
            worker.join().unwrap().expect_err("it refuses");
        });
        assert_eq!(
            refusals.take(),
            Vec::<String>::new(),
            "the link's row says it"
        );
    }

    /// A stand-in `ssh` in `dir` with a model of the master: `master` holds the pid of the one on
    /// the path. `-O check` names it, `-O stop` lets it go, a start puts its own there after a
    /// while — not before `wait` is gone — and leaves a process behind, or marks `orphan` where one
    /// is there already. As ssh does, it closes what it inherits first.
    fn modelled(dir: &Path) -> PathBuf {
        let ssh = dir.join("ssh");
        let d = dir.display();
        crate::testutil::write_stub(
            &ssh,
            format!(
                "#!/bin/sh\n\
                 exec 3>&-\n\
                 printf '%s\\n' \"$*\" >> {d}/calls\n\
                 case \" $* \" in\n\
                 *' -O check '*)\n\
                 [ -f {d}/master ] || exit 255\n\
                 echo \"Master running (pid=$(cat {d}/master))\" >&2 ;;\n\
                 *' -O stop '*) rm -f {d}/master ;;\n\
                 *' -f -N '*)\n\
                 sleep 0.2; while [ -f {d}/wait ]; do sleep 0.05; done\n\
                 [ -f {d}/master ] && : > {d}/orphan\n\
                 sleep 30 >/dev/null 2>&1 & echo $! | tee -a {d}/left > {d}/master ;;\n\
                 *) exit 1 ;;\n\
                 esac\n"
            ),
        );
        ssh
    }

    /// What the model's starts left behind goes with the test.
    struct Left(PathBuf);

    impl Drop for Left {
        fn drop(&mut self) {
            let left = std::fs::read_to_string(&self.0).unwrap_or_default();
            for pid in left.lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
                // SAFETY: a signal to the stand-in's own child, by the pid it wrote.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }

    fn calls(dir: &Path, word: &str) -> usize {
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap_or_default();
        calls.lines().filter(|l| l.contains(word)).count()
    }

    /// 19 §2: starts at once on one path make one master and leave no other process with a
    /// connection: the check and the start are one step under the lock, which nobody holds once
    /// it is done, though the master runs on.
    #[test]
    fn nc_starts_at_once_make_one_master() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let _left = Left(dir.join("left"));
        let ssh = modelled(dir);
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| held(&ssh, "box", dir, &mut Vec::new()).expect("a master"));
            }
        });
        assert_eq!(calls(dir, "-f -N"), 1, "one start");
        assert!(!dir.join("orphan").exists());
        let free = lock("box", &config(dir), Duration::ZERO, false).unwrap();
        assert!(free.is_some(), "the master kept the lock");
    }

    /// 19 §2: a start outlives the sopen that made it — quit or killed, and opened again — so it
    /// holds the lock itself, until it has its master or has failed: the next sopen waits, and
    /// uses that master, where a second one would lose the path and stay connected for good.
    #[test]
    fn nc_a_start_whose_sopen_went_keeps_the_lock() {
        const HERE: &str = "SOPEN_TEST_START_LEFT_IN";
        if let Some(dir) = std::env::var_os(HERE).map(PathBuf::from) {
            // The sopen that goes.
            let _ = held(&dir.join("ssh"), "box", &dir, &mut Vec::new());
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let _left = Left(dir.join("left"));
        let ssh = modelled(dir);
        std::fs::write(dir.join("wait"), "").unwrap();
        let name = "remote::sftp::master::tests::nc_a_start_whose_sopen_went_keeps_the_lock";
        let mut gone = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--test-threads=1"])
            .env(HERE, dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(60);
        while calls(dir, "-f -N") == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        gone.kill().unwrap();
        gone.wait().unwrap();
        assert_eq!(calls(dir, "-f -N"), 1, "a start on its way");
        let free = || lock("box", &config(dir), Duration::ZERO, false).unwrap();
        assert!(
            free().is_none(),
            "the lock went with the sopen that took it"
        );
        std::fs::remove_file(dir.join("wait")).unwrap();
        held(&ssh, "box", dir, &mut Vec::new()).expect("a master");
        assert_eq!(calls(dir, "-f -N"), 1, "a second start");
        assert!(!dir.join("orphan").exists());
        assert!(free().is_some(), "the master kept the lock");
    }

    /// 19 §2: the master that was looked through is told to let go of the path, never to exit,
    /// and a new one takes it; one that took its place meanwhile is left alone, and none there is
    /// only started.
    #[test]
    fn nc_a_dead_master_is_replaced_and_another_ones_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let _left = Left(dir.join("left"));
        let (ssh, config) = (modelled(dir), config(dir));
        let renewed = |seen| renew_on(ssh.as_os_str(), "box", &config, seen).unwrap();
        let there = || running(ssh.as_os_str(), "box", &config, LOCAL_LIMIT);
        assert_eq!(there(), None);
        assert_eq!(renewed(None), Renewed::Started);
        assert_eq!(calls(dir, "-O stop"), 0, "nothing to stop");
        let first = there().expect("a master, by its pid");
        assert_eq!(renewed(Some(first)), Renewed::Started);
        assert_eq!((calls(dir, "-O stop"), calls(dir, "-O exit")), (1, 0));
        let second = there().expect("a master");
        assert_ne!(first, second);
        assert_eq!(renewed(Some(first)), Renewed::Another);
        assert_eq!(renewed(None), Renewed::Another);
        assert_eq!((there(), calls(dir, "-f -N")), (Some(second), 2));
        assert!(!dir.join("orphan").exists());
    }

    /// What a run killed at its limit had written, the limit long enough for it to have begun on
    /// a loaded machine: tried with longer ones until it had.
    fn started_within(run: impl Fn(Duration) -> Option<String>) -> String {
        let limits = [1, 5, 20, 60].map(Duration::from_secs);
        let wrote = limits.into_iter().find_map(run);
        wrote.expect("it never began")
    }

    /// 19 §2: a run over its limit goes with its whole group — what it started too — and is
    /// reaped: nothing of it is left.
    #[test]
    fn nc_a_run_over_its_limit_is_gone_with_its_group() {
        let tmp = tempfile::tempdir().unwrap();
        let pids = tmp.path().join("pids");
        let pids = started_within(|limit| {
            let mut cmd = Command::new("sh");
            cmd.arg("-c").arg(format!(
                "sleep 600 & echo $! > {0}.new; echo $$ >> {0}.new; mv {0}.new {0}; wait",
                pids.display()
            ));
            assert!(
                bounded(cmd, limit, Stream::Null).unwrap().is_none(),
                "it ended"
            );
            std::fs::read_to_string(&pids).ok()
        });
        let pids: Vec<i32> = pids.lines().map(|l| l.parse().unwrap()).collect();
        assert_eq!(pids.len(), 2);
        let until = Instant::now() + Duration::from_secs(60);
        for pid in pids {
            // SAFETY: signal 0 only asks whether the pid is there.
            while unsafe { libc::kill(pid, 0) } == 0 {
                assert!(Instant::now() < until, "{pid} is still there");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// 19 §2's look: a session over the master that is there and nothing else — an ssh that cannot
    /// connect, make a master or ask — and gone, reaped, when there is none in time.
    #[test]
    fn nc_a_look_that_gets_no_session_in_time_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = tmp.path().join("ssh");
        let d = tmp.path().display();
        let stub = format!("#!/bin/sh\necho \"$$ $*\" > {d}/ran\nexec sleep 600\n");
        crate::testutil::write_stub(&ssh, stub);
        let spec = crate::target::parse("box:/").unwrap();
        let crate::target::Target::Remote(spec) = spec else {
            panic!("a host");
        };
        let config = config(tmp.path());
        let ran = started_within(|limit| {
            let ssh = ssh.as_os_str();
            let look = super::super::SftpRemote::over_master(ssh, &spec, &config, limit);
            let e = look.err().expect("no session");
            assert!(crate::remote::is_link_lost(&e), "{e:#}");
            std::fs::read_to_string(tmp.path().join("ran")).ok()
        });
        let (pid, words) = ran.trim().split_once(' ').unwrap();
        let only = super::super::MASTER_ONLY_OPTIONS.join(" ");
        let control = config.control_path.display();
        assert_eq!(words, format!("-S {control} {only} -T -s box -- sftp"));
        // SAFETY: signal 0 only asks whether the pid is there.
        assert_ne!(unsafe { libc::kill(pid.parse().unwrap(), 0) }, 0, "left");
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
