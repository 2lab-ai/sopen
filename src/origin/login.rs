//! The login (16 §3): every step on sopen's ControlMaster for B.
//!
//! 1. `ssh -G B` (with the control path, `remotecommand`, `requesttty`) and the master — the one
//!    login — with the session's SFTP channel over it (`SftpRemote::connect_on`).
//! 2. The probe ([`super::probe`]), one ssh call.
//! 3. The run folder and 4. the install ([`super::install`]) over that SFTP.
//! 5. A's listener `<state>/rev-<id>.sock` (dead ones swept first), then `ssh -S <ctl> -O forward
//!    -R <run>/<id>.sock:<listener> B` on the master — never `-R` on the interactive ssh. Exit
//!    255 (B refuses stream-local forwarding, the path is taken): one warning, a plain session.
//! 6. The session: `ssh <master args> <-t|-T|-tt> -o RemoteCommand=none B -- exec sh -c '<BOOT>'
//!    sopen-ssh <sock> <label> <client dir> <command or "">`, every word through
//!    `forward::quote` — that quoting, not the login shell's choice, keeps fish off BOOT.
//! 7. The end, on the session's exit, SIGHUP, SIGTERM or SIGINT: only if `-O check` answers,
//!    `-O cancel -R <spec>` and B's socket removed over the session's SFTP when lstat shows a
//!    socket there; each step within 5 s, none starting a login. A's listener unlinked. Every
//!    line said here ignores write errors (after SIGHUP the terminal is gone).
//!
//! Without a client for B, a probe that does not answer, no run folder or no forward, the
//! session is a plain one: BOOT with no socket, B's own `sopen`.

use super::handler::{self, Handler};
use super::install::{self, Client, Installed, LocalBin};
use super::probe::{self, Probe};
use crate::cache::Dirs;
use crate::forward::{self, quote};
use crate::remote::{self, RemoteFs, SftpRemote, SshConfig};
use crate::target::RemoteSpec;
use anyhow::{anyhow, Context, Result};
use origin_proto::session::socket_name;
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::io::{IsTerminal as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most an end step may take (16 §3.7).
pub const END_STEP: Duration = Duration::from_secs(5);

/// A Unix socket's path on macOS holds 104 bytes with its NUL (`sun_path`).
const LISTENER_MAX: usize = 103;

/// The debug-build hook that gives a test's client file in place of the embedded ones (a test
/// build carries none). The release build never reads it.
pub const TEST_CLIENT_ENV: &str = "SOPEN_TEST_REMOTE_CLIENT";

/// BOOT (16 §3.6), POSIX `sh`, one line: the session's variables and the client first on PATH
/// when there is a socket; then the command through B's shell, or `/etc/motd` (unless
/// `~/.hushlogin`) and B's login shell. A login shell's startup may put other folders in front
/// again (measured: fish's config with brew's `shellenv`); fish is given the client's folder
/// once more after its config (`-C`, `--init-command`: `$5`, [`fish_init`]) — nothing of the
/// owner's files is touched. Other shells rely on B's sopen honouring the session (SS-real).
pub const BOOT: &str = concat!(
    r#"sock=$1; label=$2; dir=$3; cmd=$4; init=$5;"#,
    r#" if [ -n "$sock" ]; then SOPEN_ORIGIN_SOCK=$sock; SOPEN_ORIGIN=$label; export SOPEN_ORIGIN_SOCK SOPEN_ORIGIN; fi;"#,
    r#" if [ -n "$dir" ]; then PATH=$dir:$PATH; export PATH; fi;"#,
    r#" fish=; case ${SHELL:-} in */fish|fish) if [ -n "$init" ]; then fish=1; fi;; esac;"#,
    r#" if [ -n "$cmd" ]; then if [ -n "$fish" ]; then exec "$SHELL" -C "$init" -c "$cmd"; fi; exec "${SHELL:-/bin/sh}" -c "$cmd"; fi;"#,
    r#" if [ ! -e "$HOME/.hushlogin" ] && [ -r /etc/motd ]; then cat /etc/motd; fi;"#,
    r#" if [ -n "$fish" ]; then exec "$SHELL" -l -C "$init"; fi;"#,
    r#" exec "${SHELL:-/bin/sh}" -l"#
);

/// What fish runs after its config in the session (16 §3.6): the client's folder first on PATH
/// again, the folder one word by [`quote`]'s rules (they read the same in fish). Nothing
/// without a folder.
pub fn fish_init(client_dir: &str) -> String {
    if client_dir.is_empty() {
        return String::new();
    }
    format!("set -gx PATH {} $PATH", quote(client_dir))
}

/// The session's words for B's sshd: `exec sh -c <BOOT> sopen-ssh <sock> <label> <client dir>
/// <command> <fish init>`, every word but `exec` quoted ([`quote`]).
pub fn session_words(sock: &str, label: &str, client_dir: &str, command: &str) -> Vec<String> {
    let init = fish_init(client_dir);
    std::iter::once("exec".to_string())
        .chain(
            [
                "sh",
                "-c",
                BOOT,
                "sopen-ssh",
                sock,
                label,
                client_dir,
                command,
                &init,
            ]
            .into_iter()
            .map(quote),
        )
        .collect()
}

/// The session's terminal (16 §3.6): `-tt` for `RequestTTY force`; `-t` for `yes`, or `auto`
/// with no command and A's stdin a terminal; else `-T`. `request_tty` as `ssh -G` prints it.
pub fn tty_flag(request_tty: &str, command: bool, stdin_tty: bool) -> &'static str {
    match request_tty {
        "force" => "-tt",
        "true" | "yes" => "-t",
        "auto" if !command && stdin_tty => "-t",
        _ => "-T",
    }
}

/// `ssh <connection> <tty> -o RemoteCommand=none <dest> -- <words>`.
pub fn session_args(
    connection: Vec<OsString>,
    tty: &str,
    dest: &str,
    words: Vec<String>,
) -> Vec<OsString> {
    let mut args = connection;
    args.extend([tty, "-o", "RemoteCommand=none", dest, "--"].map(OsString::from));
    args.extend(words.into_iter().map(OsString::from));
    args
}

/// `-S <ctl> -O <op> [extra…] <dest>`.
fn control_args(control: &Path, op: &str, extra: &[&str], dest: &str) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-S".into(), control.as_os_str().into(), "-O".into()];
    args.push(op.into());
    args.extend(extra.iter().map(OsString::from));
    args.push(dest.into());
    args
}

/// How long the probe may take, and how much of its output is read (16 §3.2): past either it
/// is killed, and the session is a plain one.
pub const PROBE_LIMIT: Duration = Duration::from_secs(15);
pub const PROBE_MAX: usize = 64 * 1024;

/// What a step's ssh said on its stderr that is kept: its last bytes.
const SAID_MAX: usize = 4096;

/// Runs `ssh <args>` with no input or output for at most [`END_STEP`]; its status and the last
/// line it said on its stderr, `None` when it could not run or did not end in time (then it is
/// killed and reaped).
fn run_bounded(ssh: &OsStr, args: &[OsString]) -> Option<(ExitStatus, String)> {
    crate::debug!("{}", crate::render_command(ssh, args));
    let mut cmd = Command::new(ssh);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let (status, said) = bounded(cmd, END_STEP, Pipe::Stderr, SAID_MAX).ok()?;
    let said = String::from_utf8_lossy(&said);
    let last = said
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("")
        .to_string();
    Some((status, last))
}

/// Which of a child's streams [`bounded`] reads.
#[derive(Clone, Copy)]
enum Pipe {
    Stdout,
    Stderr,
}

/// Runs `cmd` (that stream piped) for at most `limit`, reading at most `cap` bytes of it: its
/// status and what it wrote. Past the limit or the cap it is killed and reaped, and that is the
/// error. A stderr's bytes past the cap are not an error: only its last `cap` are kept.
fn bounded(
    mut cmd: Command,
    limit: Duration,
    pipe: Pipe,
    cap: usize,
) -> std::result::Result<(ExitStatus, Vec<u8>), String> {
    use std::io::Read as _;
    let mut child = cmd.spawn().map_err(|e| format!("cannot run ssh: {e}"))?;
    let stream: Option<Box<dyn std::io::Read + Send>> = match pipe {
        Pipe::Stdout => child.stdout.take().map(|s| Box::new(s) as _),
        Pipe::Stderr => child.stderr.take().map(|s| Box::new(s) as _),
    };
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(mut stream) = stream {
        let spawned = std::thread::Builder::new()
            .name("sopen-ssh-read".into())
            .spawn(move || {
                let mut kept = Vec::new();
                let mut over = false;
                let mut buf = [0u8; 8192];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            kept.extend_from_slice(&buf[..n]);
                            if kept.len() > cap {
                                match pipe {
                                    Pipe::Stdout => {
                                        over = true;
                                        break;
                                    }
                                    Pipe::Stderr => {
                                        kept.drain(..kept.len() - cap);
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = tx.send((kept, over));
            });
        if spawned.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cannot read ssh's output".to_string());
        }
    }
    let until = Instant::now() + limit;
    let mut got: Option<(Vec<u8>, bool)> = None;
    loop {
        if got.is_none() {
            if let Ok(read) = rx.try_recv() {
                if read.1 {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("it said more than {cap} bytes"));
                }
                got = Some(read);
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                // The rest of what it wrote, briefly (a descendant may hold the pipe).
                let read = got.or_else(|| rx.recv_timeout(Duration::from_millis(500)).ok());
                let (kept, over) = read.unwrap_or_default();
                if over {
                    return Err(format!("it said more than {cap} bytes"));
                }
                return Ok((status, kept));
            }
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("it did not answer within {} s", limit.as_secs()));
            }
        }
    }
}

/// `sopen: <line>` on the standard error, a write error ignored.
fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "sopen: {line}");
}

/// A's listener for the session: `<state>/rev-<id>.sock`, unlinked when this goes.
pub struct Listener {
    pub path: PathBuf,
}

impl Listener {
    /// Binds `<state>/rev-<id>.sock` after the dead `rev-*.sock` there are removed (a socket
    /// whose connect is refused).
    pub fn bind(state: &Path, id: u64) -> Result<(Listener, UnixListener)> {
        sweep_dead(state);
        let path = state.join(format!("rev-{id:016x}.sock"));
        if path.as_os_str().len() > LISTENER_MAX {
            anyhow::bail!(
                "the session's socket path is too long ({} bytes): set SOPEN_STATE_DIR to a \
                 shorter folder",
                path.as_os_str().len()
            );
        }
        let listener = UnixListener::bind(&path)
            .with_context(|| format!("cannot listen on {}", path.display()))?;
        Ok((Listener { path }, listener))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The dead `rev-*.sock` of `state` removed: an lstat socket whose connect is refused.
pub fn sweep_dead(state: &Path) {
    use std::os::unix::fs::FileTypeExt as _;
    let Ok(entries) = std::fs::read_dir(state) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !(name.starts_with("rev-") && name.ends_with(".sock")) {
            continue;
        }
        let path = entry.path();
        let socket = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket());
        if !socket {
            continue;
        }
        match UnixStream::connect(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                let _ = std::fs::remove_file(&path);
            }
            got => crate::debug!("{} kept: {got:?}", path.display()),
        }
    }
}

/// The client for B's `uname -s` / `uname -m`: the embedded one, or a debug build's test file.
fn client_for(os: &str, arch: &str) -> std::result::Result<(Cow<'static, [u8]>, [u8; 32]), String> {
    if cfg!(debug_assertions) {
        if let Some(file) = std::env::var_os(TEST_CLIENT_ENV).filter(|f| !f.is_empty()) {
            let bytes = std::fs::read(&file).map_err(|e| format!("{TEST_CLIENT_ENV}: {e}"))?;
            use sha2::{Digest, Sha256};
            let sha = Sha256::digest(&bytes).into();
            return Ok((Cow::Owned(bytes), sha));
        }
    }
    match crate::remote_clients::remote_client(os, arch) {
        Some((bytes, sha)) => Ok((Cow::Borrowed(bytes), sha)),
        None if !crate::remote_clients::carries_clients() => {
            Err(crate::remote_clients::NO_CLIENT.to_string())
        }
        None => Err(format!("sopen has no client for {os} {arch}")),
    }
}

/// What the session carries when the forward is up.
struct Origin {
    /// B's socket.
    sock: String,
    installed: Installed,
    /// Ends the forward when it goes (16 §3.7) — whatever way `run` leaves.
    _forwarded: Forwarded,
    _listener: Listener,
}

/// The forward's owner from the moment it is up: when this goes — the session's end, or any
/// early way out of `run` after the forward (an error, a panic) — the end of 16 §3.7 runs.
pub struct Forwarded {
    pub ssh: OsString,
    pub dest: String,
    pub control: PathBuf,
    /// `-R`'s spec, for the cancel.
    pub spec: String,
    /// B's socket.
    pub sock: String,
    pub fs: Arc<Mutex<Box<dyn RemoteFs + Send>>>,
}

impl Drop for Forwarded {
    fn drop(&mut self) {
        end(
            &self.ssh,
            &self.dest,
            &self.control,
            &self.spec,
            &self.sock,
            &self.fs,
        );
    }
}

/// `sopen B` / `sopen ssh B [command…]`: the login, its exit code (the session's).
pub fn run(dest: &str, command: Option<String>, dirs: &Dirs) -> Result<u8> {
    let ssh = OsStr::new("ssh");
    let state = &dirs.state;
    let config = remote::ssh_config(dest, state)?;
    let spec = RemoteSpec {
        user: None,
        host: dest.to_string(),
        path: String::new(),
    };
    let mut sftp = SftpRemote::connect_on(&spec, &config).map_err(|e| anyhow!("{e:#}"))?;
    let id = super::random_u64();
    let set = set_up(ssh, dest, &config, &mut sftp, id, state);
    let fs: Arc<Mutex<Box<dyn RemoteFs + Send>>> = Arc::new(Mutex::new(Box::new(sftp)));
    let label = forward::short_hostname()
        .filter(|l| origin_proto::check_label(l))
        .unwrap_or_else(|| "origin".to_string());
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let origin = match set {
        Ok(Some((probe, installed, run))) => {
            let sock = format!("{run}/{}", socket_name(id));
            // Everything that can fail here is done before the forward: once it is up, its
            // owner ends it whatever happens next.
            let up = listen(state, id, label.clone(), started, dest, &config, &fs).and_then(
                |listener| {
                    let spec = forward_up(ssh, dest, &config, &listener.path, &sock)?;
                    let forwarded = Forwarded {
                        ssh: ssh.to_os_string(),
                        dest: dest.to_string(),
                        control: config.control_path.clone(),
                        spec,
                        sock: sock.clone(),
                        fs: fs.clone(),
                    };
                    Ok((listener, forwarded))
                },
            );
            match up {
                Ok((listener, forwarded)) => {
                    say(&first_line(&installed, &probe));
                    Some(Origin {
                        sock,
                        installed,
                        _forwarded: forwarded,
                        _listener: listener,
                    })
                }
                Err(why) => {
                    say(&format!(
                        "{why}; a plain session — sopen there opens on {dest}"
                    ));
                    None
                }
            }
        }
        Ok(None) => None,
        Err(e) => {
            say(&format!("{e:#}; a plain session"));
            None
        }
    };
    let command = command.or_else(|| config.remote_command.clone());
    let tty = tty_flag(
        &config.request_tty,
        command.is_some(),
        std::io::stdin().is_terminal(),
    );
    let words = match &origin {
        Some(o) => session_words(
            &o.sock,
            &label,
            &o.installed.client_dir,
            command.as_deref().unwrap_or(""),
        ),
        None => session_words("", "", "", command.as_deref().unwrap_or("")),
    };
    let args = session_args(remote::connection_args_for(&config), tty, dest, words);
    let ended = session(ssh, &args);
    // The forward's end, then A's listener.
    drop(origin);
    // The SFTP session is left to the process's end: a link that is gone could hold its close.
    std::mem::forget(fs);
    ended
}

/// Steps 2–4: the probe, the client, the run folder, the install. `Ok(None)` (said already): a
/// plain session.
fn set_up(
    ssh: &OsStr,
    dest: &str,
    config: &SshConfig,
    sftp: &mut dyn crate::remote::ops::FileOps,
    id: u64,
    state: &Path,
) -> Result<Option<(Probe, Installed, String)>> {
    let args = forward::ssh_args(
        remote::connection_args_for(config),
        false,
        false,
        dest,
        probe::words(id),
    );
    crate::debug!("{}", crate::render_command(ssh, &args));
    let mut cmd = Command::new(ssh);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (status, out) = bounded(cmd, PROBE_LIMIT, Pipe::Stdout, PROBE_MAX)
        .map_err(|why| anyhow!("cannot read what {dest} said about itself ({why})"))?;
    let probe = probe::parse(&out, id)
        .with_context(|| format!("cannot read what {dest} said about itself ({status})"))?;
    let (bytes, sha256) = match client_for(&probe.os, &probe.arch) {
        Ok(client) => client,
        Err(why) => {
            say(&why);
            return Ok(None);
        }
    };
    let client = Client {
        bytes: &bytes,
        sha256,
    };
    let Some(run) = install::run_dir(sftp, probe.runtime_dir.as_deref(), &probe.home, probe.uid)
    else {
        say(&format!(
            "{dest} has no private folder for the session's socket; a plain session"
        ));
        return Ok(None);
    };
    let local_bin = format!("{}/.local/bin", probe.home);
    let installed = install::install(
        sftp,
        &probe.home,
        client,
        probe.real_sopen.is_some(),
        probe.on_login_path(&local_bin),
        probe.uid,
        state,
        &mut super::random_u64,
    )
    .with_context(|| format!("cannot put sopen's client on {dest}"))?;
    Ok(Some((probe, installed, run)))
}

/// Step 5, A's half: the listener and its handler, serving. `Err` is the warning line.
fn listen(
    state: &Path,
    id: u64,
    label: String,
    started: u64,
    dest: &str,
    config: &SshConfig,
    fs: &Arc<Mutex<Box<dyn RemoteFs + Send>>>,
) -> std::result::Result<Listener, String> {
    let (listener, socket) = Listener::bind(state, id).map_err(|e| format!("{e:#}"))?;
    let program = std::env::current_exe().map_err(|e| format!("cannot find this sopen: {e}"))?;
    let handler = Arc::new(Handler::new(
        label,
        started,
        dest.to_string(),
        state.to_path_buf(),
        config.control_path.clone(),
        program,
        fs.clone(),
    ));
    handler::serve(socket, handler)
        .map_err(|e| format!("cannot start the session's handler: {e}"))?;
    Ok(listener)
}

/// Step 5, the forward on the master: its `-R` spec. `Err` is the warning line, with the last
/// line ssh said (the only line said for it, 16 §3.5).
fn forward_up(
    ssh: &OsStr,
    dest: &str,
    config: &SshConfig,
    listener: &Path,
    sock: &str,
) -> std::result::Result<String, String> {
    let spec = format!("{sock}:{}", listener.display());
    let args = control_args(&config.control_path, "forward", &["-R", &spec], dest);
    match run_bounded(ssh, &args) {
        Some((status, _)) if status.success() => Ok(spec),
        Some((status, said)) => {
            let why = if said.is_empty() {
                status.to_string()
            } else {
                crate::origin::printable(&said)
            };
            Err(format!(
                "{dest} did not take the session's socket ({why}): it refuses stream-local \
                 forwarding, or the path is taken"
            ))
        }
        None => Err(format!("the forward to {dest} did not answer")),
    }
}

/// The session's first line (16 §3.4, §4): the command a shell started before it can use; and,
/// when B has a real sopen and its login shell is not fish (whose PATH BOOT sets again after
/// its config), what to do if that sopen comes first on the session's PATH.
pub fn first_line(installed: &Installed, probe: &Probe) -> String {
    let client = &installed.client;
    let mut line =
        format!("from a shell started before this session: {client} --target origin FILE");
    if !matches!(installed.local_bin, LocalBin::Created | LocalBin::Kept) {
        let bin = installed.launcher.trim_end_matches("/sopen");
        line.push_str(&format!(" (or put {bin} first on PATH)"));
    }
    let fish = probe
        .shell
        .as_deref()
        .is_some_and(|shell| shell.rsplit('/').next() == Some("fish"));
    if probe.real_sopen.is_some() && !fish {
        line.push_str(&format!(
            "; if sopen here opens on this machine, its sopen predates sopen B sessions — run \
             sopen update there, or use {client} --target origin FILE"
        ));
    }
    line
}

/// Step 6: the session, to its end or a signal's (SIGINT, SIGTERM, SIGHUP); the exit code.
fn session(ssh: &OsStr, args: &[OsString]) -> Result<u8> {
    crate::debug!("{}", crate::render_command(ssh, args));
    let watch = forward::signals::Watch::start_with(&forward::signals::SESSION);
    let mut child = Command::new(ssh)
        .args(args)
        .spawn()
        .context("cannot run ssh (is OpenSSH installed?)")?;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(code_of(status));
        }
        if let Some(signal) = watch.signal() {
            // The session ends with sopen: ssh is told so, then waited for a bounded time.
            // SAFETY: a plain kill(2) on our child, not reaped yet.
            unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
            let until = Instant::now() + END_STEP;
            while child.try_wait()?.is_none() {
                if Instant::now() >= until {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            return Ok(u8::try_from(128 + signal).unwrap_or(1));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// ssh's status as an exit code: its own, or 128 + the signal that ended it.
fn code_of(status: ExitStatus) -> u8 {
    u8::try_from(origin_proto::ended_code(status)).unwrap_or(1)
}

/// Step 7: the forward cancelled and B's socket removed — only while the master answers.
fn end(
    ssh: &OsStr,
    dest: &str,
    control: &Path,
    spec: &str,
    sock: &str,
    fs: &Arc<Mutex<Box<dyn RemoteFs + Send>>>,
) {
    let alive = run_bounded(ssh, &control_args(control, "check", &[], dest))
        .is_some_and(|(s, _)| s.success());
    if !alive {
        return;
    }
    let _ = run_bounded(ssh, &control_args(control, "cancel", &["-R", spec], dest));
    let fs = fs.clone();
    let sock = sock.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("sopen-ssh-end".into())
        .spawn(move || {
            let mut fs = fs.lock().unwrap_or_else(|p| p.into_inner());
            // sshd never removes it (measured): an lstat socket at the recorded path, removed.
            if let Ok(Some(st)) = fs.lstat_opt(&sock) {
                if st.is_socket {
                    let _ = fs.remove(&sock);
                }
            }
            let _ = tx.send(());
        });
    if spawned.is_ok() {
        let _ = rx.recv_timeout(2 * END_STEP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, pipe: Pipe) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]).stdin(Stdio::null());
        match pipe {
            Pipe::Stdout => cmd.stdout(Stdio::piped()).stderr(Stdio::null()),
            Pipe::Stderr => cmd.stdout(Stdio::null()).stderr(Stdio::piped()),
        };
        cmd
    }

    /// Review round 1: the probe is bounded in time and in bytes — one that never ends, and one
    /// that floods, are killed and reaped, and said; one that answers is read whole.
    #[test]
    fn the_probe_is_bounded_in_time_and_bytes() {
        let started = Instant::now();
        let hung = bounded(
            sh("exec sleep 30", Pipe::Stdout),
            Duration::from_millis(300),
            Pipe::Stdout,
            1024,
        );
        assert_eq!(hung.unwrap_err(), "it did not answer within 0 s");
        assert!(started.elapsed() < Duration::from_secs(20));
        let flood = bounded(
            sh("exec yes", Pipe::Stdout),
            Duration::from_secs(60),
            Pipe::Stdout,
            1024,
        );
        assert_eq!(flood.unwrap_err(), "it said more than 1024 bytes");
        let (status, out) = bounded(
            sh("printf hi", Pipe::Stdout),
            Duration::from_secs(60),
            Pipe::Stdout,
            1024,
        )
        .unwrap();
        assert!(status.success());
        assert_eq!(out, b"hi");
        // A stderr past the cap is no error: its last bytes are kept.
        let (_, said) = bounded(
            sh(
                "i=0; while [ $i -lt 300 ]; do echo line $i >&2; i=$((i+1)); done",
                Pipe::Stderr,
            ),
            Duration::from_secs(60),
            Pipe::Stderr,
            64,
        )
        .unwrap();
        assert!(
            said.len() <= 64 && said.ends_with(b"line 299\n"),
            "{said:?}"
        );
        assert_eq!(PROBE_LIMIT, Duration::from_secs(15));
        assert_eq!(PROBE_MAX, 64 * 1024);
    }

    /// Review round 1: once the forward is up, any way out of `run` ends it — the master asked,
    /// the forward cancelled, B's socket removed (here an early `?`).
    #[test]
    fn the_forwards_owner_ends_it_on_an_early_return() {
        let tmp = tempfile::tempdir().unwrap();
        let ssh = tmp.path().join("ssh");
        crate::testutil::write_stub(
            &ssh,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}/calls'\nexit 0\n",
                tmp.path().display()
            ),
        );
        let sock = tmp.path().join("b.sock");
        drop(UnixListener::bind(&sock).unwrap());
        let fs: Arc<Mutex<Box<dyn RemoteFs + Send>>> =
            Arc::new(Mutex::new(Box::new(crate::remote::LocalFs::new())));
        let failing = || -> Result<()> {
            let _forwarded = Forwarded {
                ssh: ssh.clone().into_os_string(),
                dest: "box".into(),
                control: "/s/cm".into(),
                spec: "B:A".into(),
                sock: sock.to_str().unwrap().into(),
                fs: fs.clone(),
            };
            anyhow::bail!("the handler did not start")
        };
        assert!(failing().is_err());
        let calls = std::fs::read_to_string(tmp.path().join("calls")).unwrap();
        assert_eq!(
            calls,
            "-S /s/cm -O check box\n-S /s/cm -O cancel -R B:A box\n"
        );
        assert!(!sock.exists(), "B's socket removed");
    }

    /// 16 §3.6's terminal rule, SS-5's `RequestTTY force` with A's stdin not a terminal → `-tt`.
    #[test]
    fn the_terminal_is_as_request_tty_says() {
        assert_eq!(tty_flag("force", false, false), "-tt");
        assert_eq!(tty_flag("force", true, false), "-tt");
        assert_eq!(tty_flag("true", true, false), "-t");
        assert_eq!(tty_flag("auto", false, true), "-t");
        assert_eq!(tty_flag("auto", true, true), "-T");
        assert_eq!(tty_flag("auto", false, false), "-T");
        assert_eq!(tty_flag("false", false, true), "-T");
    }

    /// BOOT under `sh` with a stand-in login shell: the variables, the client first on PATH,
    /// the command through `$SHELL -c`; with no socket none of them; motd unless `.hushlogin`.
    #[test]
    fn boot_sets_the_session_and_runs_the_shell() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let shell = d.join("shell");
        crate::testutil::write_stub(
            &shell,
            "#!/bin/sh\nprintf '%s|' \"$@\" \"${SOPEN_ORIGIN_SOCK-unset}\" \"${SOPEN_ORIGIN-unset}\" \"${PATH%%:*}\"\n",
        );
        let boot = |args: &[&str], hush: bool| -> String {
            let home = d.join(if hush { "hush" } else { "home" });
            std::fs::create_dir_all(&home).unwrap();
            if hush {
                std::fs::write(home.join(".hushlogin"), b"").unwrap();
            }
            let words = session_words(args[0], args[1], args[2], args[3]);
            // What sshd does: the login shell runs the line.
            let out = Command::new("/bin/sh")
                .arg("-c")
                .arg(words.join(" "))
                .env_clear()
                .env("HOME", &home)
                .env("SHELL", &shell)
                .env("PATH", "/usr/bin:/bin")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let motd = std::fs::read_to_string("/etc/motd").unwrap_or_default();
        let got = boot(&["/run/s.sock", "a", "/c/dir", "ls -l 'x y'"], false);
        assert_eq!(got, "-c|ls -l 'x y'|/run/s.sock|a|/c/dir|");
        let got = boot(&["/run/s.sock", "a", "/c/dir", ""], true);
        assert_eq!(got, "-l|/run/s.sock|a|/c/dir|");
        let got = boot(&["", "", "", ""], false);
        assert_eq!(got, format!("{motd}-l|unset|unset|/usr/bin|"));
    }

    /// 16 §3.6: fish gets the client's folder again after its config (`-C`), for the login shell
    /// and a command alike; a plain session (no folder) is plain `-l`.
    #[test]
    fn boot_gives_fish_the_client_first_after_its_config() {
        let tmp = tempfile::tempdir().unwrap();
        let fish = tmp.path().join("bin/fish");
        std::fs::create_dir_all(fish.parent().unwrap()).unwrap();
        crate::testutil::write_stub(&fish, "#!/bin/sh\nprintf '%s|' \"$@\"\n");
        let run = |sock: &str, dir: &str, cmd: &str| -> String {
            let words = session_words(sock, "a", dir, cmd);
            let out = Command::new("/bin/sh")
                .arg("-c")
                .arg(words.join(" "))
                .env_clear()
                .env("HOME", tmp.path())
                .env("SHELL", &fish)
                .env("PATH", "/usr/bin:/bin")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let motd = std::fs::read_to_string("/etc/motd").unwrap_or_default();
        assert_eq!(fish_init("/c/it's"), r"set -gx PATH '/c/it'\''s' $PATH");
        assert_eq!(
            run("/run/s.sock", "/c/it's", ""),
            format!("{motd}-l|-C|set -gx PATH '/c/it'\\''s' $PATH|")
        );
        assert_eq!(
            run("/run/s.sock", "/c/dir", "ls"),
            "-C|set -gx PATH '/c/dir' $PATH|-c|ls|"
        );
        assert_eq!(run("", "", ""), format!("{motd}-l|"));
    }

    /// The real fish, when there is one (CI: `SOPEN_REQUIRE_SHELLS=1`): a config that puts its own
    /// folder first still leaves the client's first, in the login shell and a command.
    #[test]
    fn real_fish_keeps_the_client_first() {
        let Some(fish) = which_fish() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config/fish");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("config.fish"), "set -gx PATH /brew/bin $PATH\n").unwrap();
        let run = |cmd: &str, stdin: &[u8]| -> String {
            let words = session_words("/run/s.sock", "a", "/c/dir", cmd);
            let mut child = Command::new("/bin/sh")
                .arg("-c")
                .arg(words.join(" "))
                .env_clear()
                .env("HOME", tmp.path())
                .env("XDG_CONFIG_HOME", tmp.path().join("config"))
                .env("SHELL", &fish)
                .env("PATH", "/usr/bin:/bin")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            use std::io::Write as _;
            child.stdin.take().unwrap().write_all(stdin).unwrap();
            let out = child.wait_with_output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let first = |out: String| {
            out.lines()
                .last()
                .unwrap_or("")
                .split(':')
                .next()
                .map(str::to_string)
        };
        assert_eq!(first(run("printenv PATH", b"")).as_deref(), Some("/c/dir"));
        assert_eq!(
            first(run("", b"printenv PATH\n")).as_deref(),
            Some("/c/dir")
        );
    }

    /// fish on PATH, or `None` with a note — a failure under `SOPEN_REQUIRE_SHELLS=1`.
    fn which_fish() -> Option<PathBuf> {
        let found = std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join("fish"))
                .find(|p| p.is_file())
        });
        if found.is_none() {
            let require = std::env::var_os("SOPEN_REQUIRE_SHELLS").is_some_and(|v| v == "1");
            assert!(!require, "SOPEN_REQUIRE_SHELLS=1 but fish is not on PATH");
            eprintln!("note: fish is not on PATH; its BOOT test is skipped");
        }
        found
    }

    /// 16 §4: a real sopen on B and a shell other than fish — the hint; fish or no real sopen —
    /// none.
    #[test]
    fn the_first_line_hints_when_b_s_own_sopen_may_come_first() {
        let installed = Installed {
            client: "/h/.local/share/sopen/remote/abc/sopen".into(),
            client_dir: "/h/.local/share/sopen/remote/abc".into(),
            launcher: "/h/.local/share/sopen/remote/bin/sopen".into(),
            local_bin: LocalBin::RealSopen,
        };
        let probe = |real: bool, shell: &str| Probe {
            os: "Linux".into(),
            arch: "x86_64".into(),
            home: "/h".into(),
            runtime_dir: None,
            uid: 1,
            real_sopen: real.then(|| "/usr/local/bin/sopen".into()),
            login_path: String::new(),
            shell: (!shell.is_empty()).then(|| shell.into()),
        };
        let hint = "; if sopen here opens on this machine, its sopen predates sopen B sessions \
                    — run sopen update there, or use /h/.local/share/sopen/remote/abc/sopen \
                    --target origin FILE";
        let line = first_line(&installed, &probe(true, "/bin/bash"));
        assert!(line.starts_with(
            "from a shell started before this session: /h/.local/share/sopen/remote/abc/sopen \
             --target origin FILE (or put /h/.local/share/sopen/remote/bin first on PATH)"
        ));
        assert!(line.ends_with(hint), "{line}");
        assert!(first_line(&installed, &probe(true, "")).ends_with(hint));
        assert!(!first_line(&installed, &probe(true, "/usr/bin/fish")).contains("predates"));
        assert!(!first_line(&installed, &probe(false, "/bin/zsh")).contains("predates"));
        // Something not ours at `~/.local/bin/sopen`: the PATH hint stays.
        let other = Installed {
            local_bin: LocalBin::Other,
            ..installed.clone()
        };
        assert!(first_line(&other, &probe(false, "/usr/bin/fish"))
            .contains("(or put /h/.local/share/sopen/remote/bin first on PATH)"));
        let kept = Installed {
            local_bin: LocalBin::Kept,
            ..installed
        };
        assert!(!first_line(&kept, &probe(false, "/usr/bin/fish")).contains("first on PATH"));
    }

    /// 16 §3.6: the session's words are quoted as `forward` quotes them — `'` and `\` too.
    #[test]
    fn the_session_argv_is_exact() {
        let args = session_args(
            vec!["-S".into(), "/s/cm".into()],
            "-t",
            "box",
            session_words("/r/0.sock", "a'b", "/c", ""),
        );
        let args: Vec<String> = args.into_iter().map(|a| a.into_string().unwrap()).collect();
        assert_eq!(
            args,
            [
                "-S",
                "/s/cm",
                "-t",
                "-o",
                "RemoteCommand=none",
                "box",
                "--",
                "exec",
                "'sh'",
                "'-c'",
                &quote(BOOT),
                "'sopen-ssh'",
                "'/r/0.sock'",
                r"'a'\''b'",
                "'/c'",
                "''",
                r"'set -gx PATH '\''/c'\'' $PATH'"
            ]
        );
    }

    /// 16 §3.5: a dead `rev-*.sock` (connect refused) is removed; a live one, or another name,
    /// is not.
    #[test]
    fn dead_listeners_are_swept() {
        // Alone: a listener another test's fork caught (macOS sets close-on-exec after the
        // socket is made) would still answer.
        if crate::testutil::rerun_alone("origin::login::tests::dead_listeners_are_swept") {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (live, _held) = Listener::bind(tmp.path(), 1).unwrap();
        let dead = tmp.path().join(format!("rev-{:016x}.sock", 2));
        drop(UnixListener::bind(&dead).unwrap());
        let other = tmp.path().join("cm-x.sock");
        drop(UnixListener::bind(&other).unwrap());
        assert!(dead.exists());
        let (_third, _l3) = Listener::bind(tmp.path(), 3).unwrap();
        assert!(!dead.exists());
        assert!(live.path.exists());
        assert!(other.exists());
        let path = live.path.clone();
        drop(live);
        assert!(!path.exists());
    }
}
