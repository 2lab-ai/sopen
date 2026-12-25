//! [`RemoteFs`] over SFTP (spec §4). Transport is the system `ssh` binary, so `~/.ssh/config`
//! (aliases, ProxyJump, agent, keys) applies exactly as it does to `ssh <alias>`. One multiplexed
//! master per host: `ControlMaster=auto`, `ControlPath=<state>/cm-%C`, `ControlPersist=60s`;
//! a later run within the minute reuses it. Nothing runs on the remote but sshd's sftp subsystem.
//!
//! Nothing waits forever: the master sends keepalives (a dead link fails in ~30 s), every
//! metadata request has [`META_TIMEOUT`], and a transfer fails after [`STALL_TIMEOUT`] without
//! progress. A request that changes the remote and times out is reported as
//! [`OutcomeUnknown`](super::OutcomeUnknown), never as "nothing written".

mod master;
mod ops;
mod patch;
mod ranged;
mod rename;
mod treefs;
#[cfg(test)]
pub(crate) use treefs::hosted::Hosted;
mod writes;

use master::ensure_master;
#[cfg(test)]
pub(crate) use master::unasked_refusal;
pub(crate) use master::{
    asking, needs_login, quiet, refusal_row, renew, running, terminal_latched, Renewed, LINK_LIMIT,
    LOCAL_LIMIT,
};
pub use master::{latch_terminal, take_refusals};
#[cfg(test)]
pub(crate) use ranged::{SftpRanged, Timing};
pub(crate) use writes::{Counted, Writes};

use super::ranged::Pipeline;
use super::{
    link_lost, unknown, CreateError, Created, Entry, Hashing, Like, Ranged, Refused, RemoteFs,
    Stat, Uploaded,
};
use crate::target::RemoteSpec;
use anyhow::{anyhow, bail, Context, Result};
use bytes::BytesMut;
use openssh_sftp_client::error::{Error as SftpErr, SftpErrorKind};
use openssh_sftp_client::file::File;
use openssh_sftp_client::fs::Fs;
use openssh_sftp_client::metadata::{MetaData, MetaDataBuilder, Permissions};
use openssh_sftp_client::{Sftp, SftpOptions};
use std::ffi::OsString;
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;

/// macOS `sun_path` holds 104 bytes; ssh binds the master at `<ControlPath>.<16 random>` first.
const MAX_SOCKET_PATH: usize = 103 - 17;

/// Bytes per local read when uploading (and per request of 3a426b6's read loop, kept for tests).
const CHUNK: usize = 256 * 1024;

/// One metadata request (stat, open, rename, setstat, …).
pub const META_TIMEOUT: Duration = Duration::from_secs(30);
/// A transfer that makes no progress for this long fails.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(60);

pub struct SftpRemote {
    /// `None` only while the session is the transport of a stream (`sftp/ranged.rs`).
    rt: Option<Runtime>,
    sftp: Option<Sftp>,
    fs: Option<Fs>,
    /// What the session's request pipe has taken (`sftp/writes.rs`).
    writes: Arc<Writes>,
    /// The second `sftp` channel of the same master, for SFTP's plain rename (`sftp/rename.rs`,
    /// 04 §5.6): opened when a folder rename or a publish without `hardlink@` first needs it.
    plain: rename::Slot,
    /// Stat requests sopen sent (tests: a listing must not stat every name).
    #[cfg(test)]
    stats: u64,
    /// Tests: the chunk of an upload (counted from 1) whose write fails.
    #[cfg(test)]
    fail_chunk: Option<usize>,
}

/// How long a failed start waits for the sftp subsystem to exit, to say how it ended.
const STARTUP_EXIT_WAIT: Duration = Duration::from_secs(2);

/// How much of what the local `ssh` said on its stderr is kept: its last bytes.
const SAID_MAX: usize = 4096;
/// How long a failed start waits, once `ssh` has exited, for the rest of what it said.
const SAID_WAIT: Duration = Duration::from_millis(500);

/// What the local `ssh` of a session said on its stderr, bounded to its last [`SAID_MAX`]
/// bytes. `ssh` reports there that the server would not open a session (sshd's `MaxSessions`,
/// 06 §6): only with these words in the error can a window say why.
#[derive(Default)]
struct Said(std::sync::Mutex<Vec<u8>>);

impl Said {
    fn add(&self, bytes: &[u8]) {
        let mut kept = self.0.lock().unwrap_or_else(|p| p.into_inner());
        kept.extend_from_slice(bytes);
        let over = kept.len().saturating_sub(SAID_MAX);
        kept.drain(..over);
    }

    /// The words, on one line; `None` when it said nothing.
    fn text(&self) -> Option<String> {
        let kept = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let text = String::from_utf8_lossy(&kept);
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        (!line.is_empty()).then_some(line)
    }

    /// What it said, as it came (its last [`SAID_MAX`] bytes).
    fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// Reads what `ssh` writes to `stderr` to its end into a [`Said`], on a thread of its own: the
/// pipe is drained whatever the session's runtime is doing — it is driven only inside sopen's
/// own calls, and a parked runtime reads nothing — so an `ssh` that writes there for as long as
/// the session lives never blocks on a full pipe, and only its last bytes are held. `None` when
/// the pipe cannot be handed to a thread (then nothing is kept, and nothing is read).
fn listen(stderr: impl std::os::fd::AsFd) -> Option<Listening> {
    // A handle of the thread's own on the pipe, made blocking: the caller's goes when it drops
    // its end, and the two share one open file description (hence one blocking mode).
    let fd = stderr.as_fd().try_clone_to_owned().ok()?;
    // SAFETY: `fd` is a descriptor this function owns; F_GETFL / F_SETFL only read and set its
    // status flags.
    let cleared = unsafe {
        use std::os::fd::AsRawFd as _;
        let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
        flags >= 0 && libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK) == 0
    };
    if !cleared {
        return None;
    }
    let said = Arc::new(Said::default());
    let into = said.clone();
    let thread = std::thread::Builder::new()
        .name("sopen-ssh-stderr".into())
        .spawn(move || {
            use std::io::Read as _;
            let mut from = std::fs::File::from(fd);
            let mut buf = [0u8; 1024];
            loop {
                match from.read(&mut buf) {
                    Ok(0) => return,
                    Ok(n) => into.add(&buf[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => return,
                }
            }
        })
        .ok()?;
    Some(Listening { said, thread })
}

/// `ssh`'s stderr being read ([`listen`]): the thread ends when `ssh` closes it.
struct Listening {
    said: Arc<Said>,
    thread: std::thread::JoinHandle<()>,
}

impl Listening {
    /// What it said, once it has said all of it or `limit` has passed.
    async fn heard(&self, limit: Duration) -> &Said {
        let _ = tokio::time::timeout(limit, async {
            while !self.thread.is_finished() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        &self.said
    }

    /// [`Listening::heard`] outside a runtime, the thread waited for by polling.
    fn heard_by(&self, limit: Duration) -> &Said {
        let until = std::time::Instant::now() + limit;
        while !self.thread.is_finished() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        &self.said
    }
}

/// `error`, with what `ssh` said about it.
fn with_said(error: anyhow::Error, said: &Said) -> anyhow::Error {
    match said.text() {
        Some(text) => anyhow!("{error:#}: ssh said: {text}"),
        None => error,
    }
}

/// Starts the SFTP subsystem over `session` and the client on it, its request pipe counted by
/// `writes`. The same steps as the crate's `Sftp::from_clonable_session`, which keeps the pipe to
/// itself: the subsystem's stdin and stdout piped; its stderr read to its end on a thread of its
/// own ([`listen`]), which keeps only its last bytes — a failed start says them (06 §6: a
/// session the server refused is reported there, and nowhere else). The child is kept as the
/// session's auxiliary data, which the crate drops only after its flush and read tasks have
/// ended — the local `ssh` must outlive every byte written to it. Dropping the `Arc<Session>`
/// with it never stops the shared master: a resumed session does not `-O exit`.
///
/// Until the session is up the child is shared with this function, so that a failed start can
/// still say how the subsystem ended — no subsystem, a server that exited 127 — as the crate's
/// own session task does (`openssh_session.rs:106-116`).
async fn start_sftp(session: Arc<openssh::Session>, writes: Arc<Writes>) -> Result<Sftp> {
    let mut child = openssh::Session::to_subsystem(session, "sftp")
        .stdin(openssh::Stdio::piped())
        .stdout(openssh::Stdio::piped())
        .stderr(openssh::Stdio::piped())
        .spawn()
        .await?;
    let listening = child.stderr().take().and_then(listen);
    let stdin = child
        .stdin()
        .take()
        .context("the sftp subsystem has no stdin")?;
    let stdout = child
        .stdout()
        .take()
        .context("the sftp subsystem has no stdout")?;
    let child = Arc::new(std::sync::Mutex::new(Some(child)));
    let keep = openssh_sftp_client::SftpAuxiliaryData::Arced(child.clone());
    let exited = move || child.lock().unwrap().take().map(|c| c.wait());
    start_on(stdin, stdout, listening, keep, exited, writes).await
}

/// The SFTP subsystem through the master only (16 §6): `ssh <master-only options> -T -s <dest>
/// -- sftp`, run here ([`own_subsystem_args`]) — never the crate's ssh — then the client on its
/// pipes as [`start_sftp`] does. `ssh`: the program to run; `kept`: where it is, for a caller that
/// gives the start up.
async fn start_sftp_own(
    ssh: &std::ffi::OsStr,
    args: Vec<OsString>,
    writes: Arc<Writes>,
    kept: Arc<std::sync::Mutex<Option<tokio::process::Child>>>,
) -> Result<Sftp> {
    crate::debug!("{}", crate::render_command(ssh, &args));
    let mut child = tokio::process::Command::new(ssh)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("cannot run ssh")?;
    let listening = child.stderr.take().and_then(listen);
    let stdin = child
        .stdin
        .take()
        .context("the sftp subsystem has no stdin")?;
    let stdout = child
        .stdout
        .take()
        .context("the sftp subsystem has no stdout")?;
    *kept.lock().unwrap_or_else(|p| p.into_inner()) = Some(child);
    let keep = openssh_sftp_client::SftpAuxiliaryData::Arced(kept.clone());
    let exited = move || {
        let taken = kept.lock().unwrap_or_else(|p| p.into_inner()).take();
        taken.map(|mut c| async move { c.wait().await.map_err(openssh::Error::ChildIo) })
    };
    start_on(stdin, stdout, listening, keep, exited, writes).await
}

/// The words of a master-only SFTP channel's ssh (16 §6): the master's `-S` and
/// [`MASTER_ONLY_OPTIONS`], no terminal, the subsystem.
pub(crate) fn own_subsystem_args(config: &SshConfig, dest: &str) -> Vec<OsString> {
    let mut args = connection_args_for(config);
    args.extend(["-T", "-s", dest, "--", "sftp"].map(OsString::from));
    args
}

/// The client on a subsystem's pipes ([`start_sftp`]'s second half; tests give it a child of
/// their own). A start that fails says how the subsystem ended (`exited`: its exit, taken
/// from whoever keeps it) and what it said on its stderr.
async fn start_on<W, R, F>(
    stdin: W,
    stdout: R,
    listening: Option<Listening>,
    keep: openssh_sftp_client::SftpAuxiliaryData,
    exited: impl FnOnce() -> Option<F>,
    writes: Arc<Writes>,
) -> Result<Sftp>
where
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
    R: tokio::io::AsyncRead + Send + 'static,
    F: Future<Output = std::result::Result<std::process::ExitStatus, openssh::Error>>,
{
    let stdin = Counted::new(stdin, writes);
    match Sftp::new_with_auxiliary(stdin, stdout, SftpOptions::default(), keep).await {
        // Our share of the child goes here: the session's is the one that keeps it.
        Ok(sftp) => Ok(sftp),
        Err(e) => {
            let failure = startup_failure(e.into(), exited(), STARTUP_EXIT_WAIT).await;
            // `ssh` has exited (or the wait ran out): the rest of what it said, then its words.
            match &listening {
                Some(listening) => Err(with_said(failure, listening.heard(SAID_WAIT).await)),
                None => Err(failure),
            }
        }
    }
}

/// A failed start, with how the subsystem ended when it ends within `limit`: a non-zero exit
/// status, or what `openssh` says of it (exit 127: "remote command not found"; 255: "the remote
/// process has terminated", ssh's own failure). A clean exit, or none in time, adds nothing.
async fn startup_failure<F>(
    error: anyhow::Error,
    exited: Option<F>,
    limit: Duration,
) -> anyhow::Error
where
    F: Future<Output = std::result::Result<std::process::ExitStatus, openssh::Error>>,
{
    let Some(exited) = exited else {
        return error;
    };
    match tokio::time::timeout(limit, exited).await {
        Ok(Ok(status)) if !status.success() => {
            anyhow!("{error:#} (the sftp subsystem exited with {status})")
        }
        Ok(Err(e)) => anyhow!("{error:#} ({:#})", anyhow::Error::from(e)),
        Ok(Ok(_)) | Err(_) => error,
    }
}

/// `Err` = the request got no reply within `limit`.
async fn within<F: Future>(limit: Duration, fut: F) -> std::result::Result<F::Output, ()> {
    tokio::time::timeout(limit, fut).await.map_err(|_| ())
}

/// Every item of `stream`, each within `limit` of the one before (`Err`: one did not come in
/// time). A listing's READDIR replies each get the timeout, not the listing as a whole: a big
/// folder on a slow link takes as long as it takes while the server answers.
async fn each_within<S: futures_core::Stream>(
    stream: S,
    limit: Duration,
) -> std::result::Result<Vec<S::Item>, ()> {
    let mut stream = std::pin::pin!(stream);
    let mut out = Vec::new();
    while let Some(item) = within(
        limit,
        std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)),
    )
    .await?
    {
        out.push(item);
    }
    Ok(out)
}

/// The runtime a session is driven by.
fn runtime() -> Result<Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the async runtime")
}

fn timed_out(what: &str, limit: Duration) -> anyhow::Error {
    link_lost(format!(
        "{what}: no reply from the server in {}s",
        limit.as_secs()
    ))
}

impl SftpRemote {
    /// Attaches to (or starts) the ssh master for `spec` and opens an SFTP channel over it.
    pub fn connect(spec: &RemoteSpec, state_dir: &Path) -> Result<Self> {
        let config = ssh_config(&spec.destination(), state_dir)?;
        Self::connect_on(spec, &config)
    }

    /// [`SftpRemote::connect`] with `ssh -G`'s answer already read (`sopen B` reads it once for
    /// its own steps too, 16 §3.1). Under `--from-origin` ([`master_only`]) the master is never
    /// started, and the SFTP channels are ssh runs of sopen's own with the master-only options:
    /// the crate's `Session::resume` passes `-S <ctl> -o BatchMode=yes` and a destination of
    /// `none`, so with the master gone its ssh would connect afresh (16 §6).
    pub(crate) fn connect_on(spec: &RemoteSpec, config: &SshConfig) -> Result<Self> {
        let there = config.control_path.exists();
        ensure_master(&spec.destination(), config)?;
        let started = Self::attach(spec, config);
        // Another sopen's link may have told that master to let go of the path just then (19 §2).
        // (Not one this run started: whoever answered its question would be asked again.)
        let gone = there && !config.control_path.exists();
        if started.is_err() && gone && !config.master_only {
            ensure_master(&spec.destination(), config)?;
            return Self::attach(spec, config);
        }
        started
    }

    /// A session over the master at `config`'s control path ([`SftpRemote::connect_on`]).
    fn attach(spec: &RemoteSpec, config: &SshConfig) -> Result<Self> {
        let dest = spec.destination();
        let rt = runtime()?;
        let writes = Arc::new(Writes::default());
        let (started, plain) = if config.master_only {
            let args = own_subsystem_args(config, &dest);
            let started = rt.block_on(within(
                META_TIMEOUT,
                start_sftp_own("ssh".as_ref(), args.clone(), writes.clone(), Arc::default()),
            ));
            (started, rename::Slot::own(args))
        } else {
            // `resume` attaches to our master and never tears it down on drop; closing the
            // session closes only the sftp channel (`Session::from_session` would `-O exit` the
            // shared master).
            let session = Arc::new(openssh::Session::resume(
                config.control_path.clone().into_boxed_path(),
                None,
            ));
            let started = rt.block_on(within(
                META_TIMEOUT,
                start_sftp(session.clone(), writes.clone()),
            ));
            (started, rename::Slot::over(session))
        };
        let sftp = match started {
            Ok(r) => r.map_err(|e| match config.master_only {
                // The master's channel would not open: the session the owner opened is gone.
                true => {
                    crate::debug!("sftp {}: {e:#}", spec.label());
                    session_ended(&dest)
                }
                false => anyhow!("cannot start sftp on {}: {e:#}", spec.label()),
            })?,
            Err(()) => {
                return Err(timed_out(
                    &format!("starting sftp on {}", spec.label()),
                    META_TIMEOUT,
                ))
            }
        };
        crate::debug!(
            "sftp {}: fsync={} posix-rename={} hardlink={} expand-path={}",
            spec.label(),
            sftp.support_fsync(),
            sftp.support_posix_rename(),
            sftp.support_hardlink(),
            sftp.support_expand_path()
        );
        Ok(Self::made(rt, sftp, writes, plain))
    }

    /// A session over the master that is there and over nothing else (19 §2's look), as a
    /// master-only run's ([`own_subsystem_args`]): with no master its ssh fails, never connects.
    /// That `ssh` (tests: a stand-in) is killed, and reaped, when there is no session within
    /// `limit`.
    pub(crate) fn over_master(
        ssh: &std::ffi::OsStr,
        spec: &RemoteSpec,
        config: &SshConfig,
        limit: Duration,
    ) -> Result<Self> {
        let only = SshConfig {
            master_only: true,
            ..config.clone()
        };
        let args = own_subsystem_args(&only, &spec.destination());
        let (rt, writes) = (runtime()?, Arc::new(Writes::default()));
        let child = Arc::default();
        let start = start_sftp_own(ssh, args.clone(), writes.clone(), Arc::clone(&child));
        let sftp = match rt.block_on(within(limit, start)) {
            Ok(started) => started?,
            Err(()) => {
                let child = child.lock().unwrap_or_else(|p| p.into_inner()).take();
                if let Some(mut child) = child {
                    let _ = rt.block_on(child.kill());
                }
                return Err(timed_out(&format!("a look at {}", spec.label()), limit));
            }
        };
        Ok(Self::made(rt, sftp, writes, rename::Slot::own(args)))
    }

    fn made(rt: Runtime, sftp: Sftp, writes: Arc<Writes>, plain: rename::Slot) -> Self {
        Self {
            rt: Some(rt),
            fs: Some(sftp.fs()),
            sftp: Some(sftp),
            writes,
            plain,
            #[cfg(test)]
            stats: 0,
            #[cfg(test)]
            fail_chunk: None,
        }
    }

    fn parts(&mut self) -> (&Runtime, &Sftp, &mut Fs) {
        let Self { rt, sftp, fs, .. } = self;
        (
            rt.as_ref().expect("open session"),
            sftp.as_ref().expect("open session"),
            fs.as_mut().expect("open session"),
        )
    }

    fn stat_by(&mut self, path: &str, follow: bool) -> Result<Option<Stat>> {
        self.stat_path(Path::new(path), follow)
    }

    /// [`SftpRemote::stat_by`] for a path of any bytes (a listed name that is not UTF-8).
    fn stat_path(&mut self, path: &Path, follow: bool) -> Result<Option<Stat>> {
        #[cfg(test)]
        {
            self.stats += 1;
        }
        let (rt, _, fs) = self.parts();
        // The path goes to the server as its bytes; it is shown (lossily) only in messages.
        let got = if follow {
            rt.block_on(within(META_TIMEOUT, fs.metadata(path)))
        } else {
            rt.block_on(within(META_TIMEOUT, fs.symlink_metadata(path)))
        };
        let shown = path.display();
        match got.map_err(|()| timed_out(&format!("stat {shown}"), META_TIMEOUT))? {
            Ok(meta) => Ok(Some(stat_of(&meta))),
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(failed(&format!("stat {shown}"), e)),
        }
    }
}

/// Did the server answer? Only an SFTP status reply (`SSH_FX_FAILURE`, `PERMISSION_DENIED`,
/// `NO_SUCH_FILE`, …) proves a request did not happen; an extension the server does not offer is
/// refused before anything is sent. Every other error — connection closed, EOF, broken pipe, a
/// garbled or unexpected reply — came after the request may have reached the server.
fn answered(e: &SftpErr) -> bool {
    matches!(e, SftpErr::SftpError(..) | SftpErr::UnsupportedExtension(_))
}

/// A failed request that reads (or writes a file sopen made and removes): refused by the server,
/// or [`LinkLost`](super::LinkLost) without its answer (19 §4). The words are the same.
fn failed(what: &str, e: SftpErr) -> anyhow::Error {
    let said = format!("cannot {what}: {e}");
    match answered(&e) {
        true => anyhow!(said),
        false => link_lost(said),
    }
}

/// A failed request that changes the remote: refused by the server, or outcome unknown.
fn failed_change(what: &str, e: SftpErr) -> anyhow::Error {
    if answered(&e) {
        anyhow!("cannot {what}: {e}")
    } else {
        unknown(format!(
            "{what}: request sent, reply lost ({e}) — it may or may not have happened"
        ))
    }
}

/// The result of a request that changes the remote: a timeout or a lost reply is
/// [`OutcomeUnknown`](super::OutcomeUnknown), never "nothing happened".
fn changed(what: &str, got: std::result::Result<Result<(), SftpErr>, ()>) -> Result<()> {
    match got {
        Ok(r) => r.map_err(|e| failed_change(what, e)),
        Err(()) => Err(unknown(format!(
            "{what}: request sent, no reply in {}s — it may or may not have happened",
            META_TIMEOUT.as_secs()
        ))),
    }
}

impl SftpRemote {
    /// [`RemoteFs::create_from`], stopped between chunks once `stop` says so
    /// ([`RemoteFs::create_from_stoppable`]).
    fn upload(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
        stop: &dyn Fn() -> bool,
    ) -> std::result::Result<Uploaded, CreateError> {
        let not_created = |e| CreateError::new(Created::No, e);
        let mut src = std::fs::File::open(local)
            .with_context(|| format!("cannot open {}", local.display()))
            .map_err(not_created)?;
        #[cfg(test)]
        let fail_at = self.fail_chunk;
        let (rt, sftp, _) = self.parts();
        rt.block_on(async {
            let opened = within(
                META_TIMEOUT,
                sftp.options().write(true).create_new(true).open(path),
            )
            .await;
            let mut file = match opened {
                Ok(Ok(file)) => file,
                Ok(Err(e)) => return Err(failed_create(path, e)),
                Err(()) => {
                    return Err(CreateError::new(
                        Created::Unknown,
                        unknown(format!(
                            "create {path}: request sent, no reply in {}s",
                            META_TIMEOUT.as_secs()
                        )),
                    ))
                }
            };
            // From here `path` is ours.
            let fill = async {
                let mut out = Hashing::new(std::io::sink());
                // Handle-based metadata updates on the open file, never by path: the owner, then
                // the permission bits without set-id bits before the content, then the full mode
                // restored after the content, so set-id bits are applied last.
                if let Some(like) = like {
                    // A refused owner change is not fatal here: the caller checks the result
                    // (a mismatch refuses the save; an owner that was already right passes).
                    let owner = MetaDataBuilder::new().id((like.uid, like.gid)).create();
                    match within(META_TIMEOUT, file.set_metadata(owner)).await {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => crate::debug!("set owner on {path}: {e}"),
                        Err(()) => {
                            return Err(timed_out(&format!("set owner on {path}"), META_TIMEOUT))
                        }
                    }
                    within(META_TIMEOUT, file.set_permissions(perms(like.mode & 0o777)))
                        .await
                        .map_err(|()| timed_out(&format!("set mode on {path}"), META_TIMEOUT))?
                        .map_err(|e| failed(&format!("set mode on {path}"), e))?;
                }
                // write_all splits at the server's write limit.
                let mut buf = vec![0u8; CHUNK];
                #[cfg(test)]
                let mut chunk = 0;
                loop {
                    if stop() {
                        return Ok(None);
                    }
                    let n = src
                        .read(&mut buf)
                        .with_context(|| format!("cannot read {}", local.display()))?;
                    if n == 0 {
                        break;
                    }
                    #[cfg(test)]
                    {
                        chunk += 1;
                        if fail_at == Some(chunk) {
                            bail!("cannot write {path}: the write failed (a test's)");
                        }
                    }
                    within(STALL_TIMEOUT, file.write_all(&buf[..n]))
                        .await
                        .map_err(|()| timed_out(&format!("write {path}"), STALL_TIMEOUT))?
                        .map_err(|e| failed(&format!("write {path}"), e))?;
                    out.write_all(&buf[..n])?;
                }
                if let Some(like) = like {
                    within(META_TIMEOUT, file.set_permissions(perms(like.mode)))
                        .await
                        .map_err(|()| timed_out(&format!("set mode on {path}"), META_TIMEOUT))?
                        .map_err(|e| failed(&format!("set mode on {path}"), e))?;
                }
                if sftp.support_fsync() {
                    within(STALL_TIMEOUT, file.sync_all())
                        .await
                        .map_err(|()| timed_out(&format!("fsync {path}"), STALL_TIMEOUT))?
                        .map_err(|e| failed(&format!("fsync {path}"), e))?;
                }
                Ok(Some(out))
            };
            let filled = fill.await;
            // The handle is closed whatever came of the content — a stop and a failure too, not
            // only a whole upload — and its answer waited for, bounded. A dropped handle's close
            // is sent but not waited for, and a failure of it is never seen (the client crate's
            // `OwnedHandle` drop).
            let closed = within(META_TIMEOUT, file.close())
                .await
                .map_err(|()| timed_out(&format!("close {path}"), META_TIMEOUT))
                .and_then(|got| got.map_err(|e| failed(&format!("close {path}"), e)));
            let ours = |e| CreateError::new(Created::Yes, e);
            match filled.map_err(ours)? {
                None => Err(ours(anyhow!(super::Cancelled))),
                Some(out) => closed.map(|()| out.finish()).map_err(ours),
            }
        })
    }
}

/// A failed exclusive open: refused by the server = not created; a lost reply = unknown.
fn failed_create(path: &str, e: SftpErr) -> CreateError {
    let created = if answered(&e) {
        Created::No
    } else {
        Created::Unknown
    };
    CreateError::new(created, failed_change(&format!("create {path}"), e))
}

impl Drop for SftpRemote {
    fn drop(&mut self) {
        drop(self.fs.take());
        if let (Some(rt), Some(sftp)) = (&self.rt, self.sftp.take()) {
            let _ = rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), sftp.close()).await
            });
        }
    }
}

/// What `ssh -G` says about the destination that sopen needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SshConfig {
    pub(crate) control_path: PathBuf,
    /// The user's config sets ConnectTimeout; sopen then leaves it alone.
    pub(crate) connect_timeout_set: bool,
    /// `remotecommand`, when the config sets one (`sopen B`'s session runs it, 16 §2).
    pub(crate) remote_command: Option<String>,
    /// `requesttty` as `ssh -G` prints it — `auto`, `true`, `false` or `force` (16 §3.6).
    pub(crate) request_tty: String,
    /// `--from-origin` (16 §6, [`master_only`]): this destination is reached through the
    /// session's master and nothing else — never started, never `ControlMaster=auto`.
    pub(crate) master_only: bool,
}

/// What every ssh a `--from-origin` run starts for B carries (16 §6): the session's master, never
/// one of its own (`ControlMaster=no`), and a proxy that fails, so a master that is gone makes
/// ssh fail instead of connecting afresh — a command-line `ProxyCommand` wins over the config's
/// `ProxyJump`, which ssh reads after it — nothing asked, and no `RemoteCommand` of the config's
/// (ssh refuses one beside a subsystem or a command: "Cannot execute command-line and remote
/// command").
pub const MASTER_ONLY_OPTIONS: [&str; 8] = [
    "-o",
    "ControlMaster=no",
    "-o",
    "ProxyCommand=false",
    "-o",
    "BatchMode=yes",
    "-o",
    "RemoteCommand=none",
];

/// `--from-origin`'s destination and the session's control path ([`master_only`]).
struct MasterOnly {
    dest: String,
    control: PathBuf,
}

static MASTER_ONLY: std::sync::OnceLock<MasterOnly> = std::sync::OnceLock::new();

/// `--from-origin <dest>` (16 §6): from now on, in this process, every ssh run for `dest` goes
/// through the session's master at `control` and nothing else ([`MASTER_ONLY_OPTIONS`]); its
/// start is never tried. Set once.
pub fn master_only(dest: &str, control: PathBuf) -> Result<()> {
    let wanted = MasterOnly {
        dest: dest.to_string(),
        control,
    };
    match MASTER_ONLY.set(wanted) {
        Ok(()) => Ok(()),
        Err(_) => bail!("the master-only destination is already set"),
    }
}

/// What a master-only run says once the session's master is gone (16 §6).
pub fn session_ended(dest: &str) -> anyhow::Error {
    anyhow!("the session to {dest} has ended")
}

/// `ControlPath=<state>/cm-%C` expanded by ssh itself (`ssh -G` prints the expanded value).
/// `pub(crate)` for `remote::exec`, which builds a git command's arguments from it (03 §3.2).
pub(crate) fn ssh_config(dest: &str, state_dir: &Path) -> Result<SshConfig> {
    ssh_config_within(dest, state_dir, LOCAL_LIMIT)
}

/// [`ssh_config`], ssh given `limit` for it.
pub(crate) fn ssh_config_within(
    dest: &str,
    state_dir: &Path,
    limit: Duration,
) -> Result<SshConfig> {
    if let Some(only) = MASTER_ONLY.get().filter(|only| only.dest == dest) {
        // Nothing of the owner's config is read for it: the session's master is the way.
        return Ok(SshConfig {
            control_path: only.control.clone(),
            connect_timeout_set: true,
            remote_command: None,
            request_tty: "false".to_string(),
            master_only: true,
        });
    }
    create_private_dir(state_dir)?;
    let pattern = state_dir.join("cm-%C");
    let mut cmd = Command::new("ssh");
    cmd.arg("-G").arg("-S").arg(&pattern).arg(dest);
    let ran = master::bounded(cmd, limit, crate::spawn::Stream::Piped)
        .context("cannot run ssh (is OpenSSH installed?)")?;
    let Some(ran) = ran else {
        bail!("ssh did not read the config for {dest} in time (ssh -G)");
    };
    if !ran.status.success() {
        bail!(
            "ssh cannot read the config for {dest}: {}",
            String::from_utf8_lossy(&ran.said).trim()
        );
    }
    let config = parse_ssh_g(&String::from_utf8_lossy(&ran.out))?;
    if config.control_path.as_os_str().len() > MAX_SOCKET_PATH {
        bail!(
            "ssh control socket path is too long ({} bytes): set SOPEN_STATE_DIR to a shorter directory",
            config.control_path.as_os_str().len()
        );
    }
    Ok(config)
}

fn parse_ssh_g(stdout: &str) -> Result<SshConfig> {
    let value = |key: &str| {
        stdout
            .lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(' ').map(str::trim))
    };
    let control_path = value("controlpath")
        .map(PathBuf::from)
        .context("ssh -G printed no controlpath")?;
    let connect_timeout_set = value("connecttimeout").is_some_and(|v| v != "none");
    let remote_command = value("remotecommand")
        .filter(|v| !v.is_empty() && *v != "none")
        .map(str::to_string);
    let request_tty = value("requesttty").unwrap_or("auto").to_string();
    Ok(SshConfig {
        control_path,
        connect_timeout_set,
        remote_command,
        request_tty,
        master_only: false,
    })
}

/// The state dir holds ssh control sockets, so it must be this account's own private
/// directory. Created 0700 (with missing parents) when absent. An existing one is opened
/// without following a symlink and checked through that descriptor — a directory owned by this
/// account — then made 0700 through the same descriptor if group or others had access; never
/// chmodded by path. Anything else is refused with one error.
fn create_private_dir(dir: &Path) -> Result<()> {
    create_private_dir_with(dir, &mut || {})
}

/// [`create_private_dir`], with `between` called between the path check and the open (tests:
/// the entry swapped meanwhile).
fn create_private_dir_with(dir: &Path, between: &mut dyn FnMut()) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    let refuse = |why: String| {
        anyhow!(
            "{} {why}; sopen keeps its ssh control sockets there — remove it or set \
             SOPEN_STATE_DIR",
            dir.display()
        )
    };
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.file_type().is_symlink() => return Err(refuse("is a symlink".into())),
        Ok(m) if !m.is_dir() => return Err(refuse("is not a directory".into())),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        Err(e) => return Err(e).with_context(|| format!("cannot stat {}", dir.display())),
    }
    between();
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir);
    let handle = match opened {
        Ok(h) => h,
        // Swapped since the check above (a symlink fails the open with ELOOP, or with ENOTDIR
        // on systems that check O_DIRECTORY first): say which, from what is there now.
        Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) => {
            let link = std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink());
            let why = if link {
                "is a symlink"
            } else {
                "is not a directory"
            };
            return Err(refuse(why.into()));
        }
        Err(e) => return Err(e).with_context(|| format!("cannot open {}", dir.display())),
    };
    let meta = handle.metadata()?;
    // SAFETY: geteuid has no preconditions and cannot fail.
    let me = unsafe { libc::geteuid() };
    if meta.uid() != me {
        return Err(refuse(format!(
            "is owned by uid {}, not this account (uid {me})",
            meta.uid()
        )));
    }
    if meta.mode() & 0o077 != 0 {
        handle
            .set_permissions(std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("cannot make {} private", dir.display()))?;
    }
    Ok(())
}

/// The connection options of sopen's multiplexed master for `dest`, for an ssh that runs a
/// command there (`--target`, spec §4a): `-S <ControlPath>` and [`master_options`]. With
/// `ControlMaster=auto` that ssh attaches to a running master or becomes one.
pub fn connection_args(dest: &str, state_dir: &Path) -> Result<Vec<OsString>> {
    Ok(connection_args_for(&ssh_config(dest, state_dir)?))
}

pub(crate) fn connection_args_for(config: &SshConfig) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-S"),
        config.control_path.clone().into_os_string(),
    ];
    if config.master_only {
        args.extend(MASTER_ONLY_OPTIONS.map(OsString::from));
        return args;
    }
    args.extend(master_options(config).into_iter().map(OsString::from));
    args
}

/// The connect's bound where the owner's config sets none.
const CONNECT_TIMEOUT: [&str; 2] = ["-o", "ConnectTimeout=15"];

/// Options for a new master: multiplexing, keepalives (a dead link drops the master after
/// ~30 s instead of hanging every request), and a connect bound unless the config has one.
/// Command-line `-o` wins over `~/.ssh/config`.
fn master_options(config: &SshConfig) -> Vec<&'static str> {
    let mut opts = vec![
        "-o",
        "ControlMaster=auto",
        "-o",
        "ControlPersist=60s",
        "-o",
        "ServerAliveInterval=10",
        "-o",
        "ServerAliveCountMax=3",
    ];
    if !config.connect_timeout_set {
        opts.extend(CONNECT_TIMEOUT);
    }
    opts
}

fn is_not_found(e: &SftpErr) -> bool {
    matches!(e, SftpErr::SftpError(SftpErrorKind::NoSuchFile, _))
}

/// Attributes the server leaves out become zeros and are named in [`Stat::missing`].
fn stat_of(meta: &MetaData) -> Stat {
    let kind = meta.file_type();
    let size = meta.len();
    let mtime = meta.modified();
    let perms = meta.permissions();
    let (uid, gid) = (meta.uid(), meta.gid());
    let missing = [
        ("size", size.is_none()),
        ("mtime", mtime.is_none()),
        ("permissions", perms.is_none()),
        ("type", kind.is_none()),
        ("owner", uid.is_none() || gid.is_none()),
    ]
    .into_iter()
    .find_map(|(name, absent)| absent.then_some(name));
    Stat {
        is_dir: kind.is_some_and(|t| t.is_dir()),
        is_file: kind.is_some_and(|t| t.is_file()),
        is_symlink: kind.is_some_and(|t| t.is_symlink()),
        is_socket: kind.is_some_and(|t| t.is_socket()),
        size: size.unwrap_or(0),
        mtime: mtime
            .map(|t| t.as_system_time())
            .unwrap_or(std::time::UNIX_EPOCH),
        mode: perms.map(|p| p.as_raw().bits()).unwrap_or(0) & 0o7777,
        uid,
        gid,
        missing,
        sha256: None,
    }
}

fn perms(mode: u32) -> Permissions {
    Permissions::from((mode & 0o7777) as u16)
}

impl RemoteFs for SftpRemote {
    fn stat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        self.stat_by(path, true)
    }

    fn lstat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        self.stat_by(path, false)
    }

    fn realpath(&mut self, path: &str) -> Result<String> {
        let expand = self.sftp.as_ref().is_some_and(|s| s.support_expand_path());
        let mut query = if path.is_empty() { "." } else { path };
        // Servers without expand-path@openssh.com: `~` and `~/…` are home-relative by hand.
        if !expand {
            if query == "~" {
                query = ".";
            } else if let Some(rest) = query.strip_prefix("~/") {
                query = if rest.is_empty() { "." } else { rest };
            }
        }
        let (rt, _, fs) = self.parts();
        let resolved = rt
            .block_on(within(META_TIMEOUT, fs.canonicalize(query)))
            .map_err(|()| timed_out(&format!("resolve {path}"), META_TIMEOUT))?
            .map_err(|e| match is_not_found(&e) {
                true => anyhow!("{path}: no such file or directory"),
                false => failed(&format!("resolve {path}"), e),
            })?;
        resolved
            .into_os_string()
            .into_string()
            .map_err(|p| anyhow!("{}: path is not valid UTF-8", p.to_string_lossy()))
    }

    fn read_head(&mut self, path: &str, max: usize) -> Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(max);
        let mut sink = |chunk: &[u8]| {
            buf.extend_from_slice(chunk);
            Ok(())
        };
        self.read_with(path, Some(max), &mut sink, &mut |_| {})?;
        Ok(buf)
    }

    fn list_dir(&mut self, path: &str) -> Result<Vec<String>> {
        let listed = self.read_dir(path)?;
        Ok(listed
            .into_iter()
            .map(|(n, _)| n.to_string_lossy().into_owned())
            .collect())
    }

    /// The readdir reply carries each name's attributes (as `lstat` gives them); only a
    /// symbolic link costs one stat more, to say what it points at, and an entry whose type the
    /// server left out an `lstat` first. Every stat goes by the name's own bytes.
    fn list_entries(&mut self, path: &str) -> Result<Vec<Entry>> {
        let listed = self.read_dir(path)?;
        let listed = listed.into_iter().map(|(n, s)| (n, Some(s))).collect();
        let dir = Path::new(path).to_path_buf();
        Ok(super::entries_from(listed, &mut |name, follow| {
            self.stat_path(&dir.join(name), follow)
        }))
    }

    fn free_space(&mut self, path: &str) -> Option<u64> {
        if !self.sftp.as_ref().is_some_and(|s| s.support_statvfs()) {
            return None;
        }
        let (rt, _, fs) = self.parts();
        match rt.block_on(within(META_TIMEOUT, fs.statvfs(path))) {
            Ok(Ok(st)) => Some(st.bavail.saturating_mul(st.frsize)),
            _ => None,
        }
    }

    fn read_to(
        &mut self,
        path: &str,
        out: &mut dyn Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        let mut sink = |chunk: &[u8]| out.write_all(chunk).map_err(anyhow::Error::from);
        self.read_with(path, None, &mut sink, progress)
    }

    fn create_from(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
    ) -> std::result::Result<Uploaded, CreateError> {
        self.upload(local, path, like, &|| false)
    }

    fn create_from_stoppable(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
        stop: &dyn Fn() -> bool,
    ) -> std::result::Result<Uploaded, CreateError> {
        self.upload(local, path, like, stop)
    }

    fn set_mode(&mut self, path: &str, mode: u32) -> Result<()> {
        let (rt, _, fs) = self.parts();
        let got = rt.block_on(within(META_TIMEOUT, fs.set_permissions(path, perms(mode))));
        changed(&format!("set mode on {path}"), got)
    }

    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        // Fs::rename sends posix-rename@openssh.com when advertised (atomic replace), plain
        // SSH_FXP_RENAME otherwise — which refuses an existing target rather than replacing it.
        let (rt, _, fs) = self.parts();
        let got = rt.block_on(within(META_TIMEOUT, fs.rename(from, to)));
        changed(&format!("rename {from} to {to}"), got)
    }

    fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
        let (rt, _, fs) = self.parts();
        let got = rt.block_on(within(META_TIMEOUT, fs.hard_link(from, to)));
        changed(&format!("link {from} to {to}"), got)
    }

    fn can_link(&self) -> bool {
        self.sftp.as_ref().is_some_and(|s| s.support_hardlink())
    }

    fn can_replace(&self) -> bool {
        self.sftp.as_ref().is_some_and(|s| s.support_posix_rename())
    }

    fn remove(&mut self, path: &str) -> Result<()> {
        let (rt, _, fs) = self.parts();
        let got = rt.block_on(within(META_TIMEOUT, fs.remove_file(path)));
        changed(&format!("remove {path}"), got)
    }

    fn patcher(&mut self) -> Option<&mut dyn super::patch::PatchFs> {
        Some(self)
    }

    fn into_ranged(self: Box<Self>, path: &str) -> std::result::Result<Box<dyn Ranged>, Refused> {
        let r = self.open_ranged(path, ranged::Timing::default())?;
        Ok(Box::new(r))
    }
}

/// One request reading `len` bytes at `off` of `file` through a clone of its handle, so the
/// offset is this request's own, never the crate's cursor — which moves by the length asked,
/// not by the bytes that came back (`openssh-sftp-client` 0.15.12, `file/mod.rs:403-428`). The
/// request is written when the future is first polled. `None`: the end of the file.
type ReadReply = Pin<Box<dyn Future<Output = ReadResult>>>;
type ReadResult = std::result::Result<Option<BytesMut>, SftpErr>;

fn read_at(file: &File, off: u64, len: u32) -> ReadReply {
    let mut file = file.clone();
    Box::pin(async move {
        use tokio::io::AsyncSeek;
        Pin::new(&mut file).start_seek(std::io::SeekFrom::Start(off))?;
        file.read(len, BytesMut::with_capacity(len as usize)).await
    })
}

/// Polls every request in `flight` in order — a new one's first poll writes it, so they go out
/// in the order pushed — and takes out those answered, with their offsets.
fn poll_replies(
    flight: &mut Vec<(u64, ReadReply)>,
    cx: &mut std::task::Context<'_>,
) -> std::task::Poll<Vec<(u64, ReadResult)>> {
    let mut ready = Vec::new();
    flight.retain_mut(|(off, reply)| match reply.as_mut().poll(cx) {
        std::task::Poll::Ready(r) => {
            ready.push((*off, r));
            false
        }
        std::task::Poll::Pending => true,
    });
    match ready.is_empty() {
        true => std::task::Poll::Pending,
        false => std::task::Poll::Ready(ready),
    }
}

impl SftpRemote {
    /// A directory's names with their attributes from the readdir reply, sorted by name
    /// (`.` and `..` left out).
    fn read_dir(&mut self, path: &str) -> Result<Vec<(std::ffi::OsString, Stat)>> {
        let (rt, _, fs) = self.parts();
        rt.block_on(async {
            let dir = within(META_TIMEOUT, fs.open_dir(path))
                .await
                .map_err(|()| timed_out(&format!("list {path}"), META_TIMEOUT))?
                .map_err(|e| failed(&format!("list {path}"), e))?;
            // Each reply within the request timeout, not the whole listing.
            let entries = each_within(dir.read_dir(), META_TIMEOUT)
                .await
                .map_err(|()| timed_out(&format!("list {path}"), META_TIMEOUT))?;
            let mut out = Vec::with_capacity(entries.len());
            for entry in entries {
                let entry = entry.map_err(|e| failed(&format!("list {path}"), e))?;
                let name = entry.filename().as_os_str().to_os_string();
                if name != "." && name != ".." {
                    out.push((name, stat_of(&entry.metadata())));
                }
            }
            out.sort_by(|a: &(std::ffi::OsString, Stat), b| a.0.cmp(&b.0));
            Ok(out)
        })
    }

    /// Reads `path` (up to `max` bytes) into `sink`, pipelined (06 §2): every request carries its
    /// own offset, a short reply is followed by a request for the rest, the bytes reach `sink`
    /// in file order, and up to 4 MiB is asked ahead ([`Pipeline`]). Fails after
    /// [`STALL_TIMEOUT`] with no reply at all. A failing `sink` (a cancel, as `Stoppable`) ends
    /// it between chunks.
    fn read_with(
        &mut self,
        path: &str,
        max: Option<usize>,
        sink: &mut dyn FnMut(&[u8]) -> Result<()>,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        let (rt, sftp, _) = self.parts();
        rt.block_on(async {
            let file = within(META_TIMEOUT, sftp.open(path))
                .await
                .map_err(|()| timed_out(&format!("open {path}"), META_TIMEOUT))?
                .map_err(|e| failed(&format!("open {path}"), e))?;
            let mut flight = Vec::new();
            let read = async {
                let mut plan = Pipeline::new(max.map(|m| m as u64));
                let mut done = 0u64;
                loop {
                    while let Some((off, len)) = plan.send() {
                        flight.push((off, read_at(&file, off, len)));
                    }
                    if plan.done() {
                        return Ok(done);
                    }
                    let replies = within(
                        STALL_TIMEOUT,
                        std::future::poll_fn(|cx| poll_replies(&mut flight, cx)),
                    )
                    .await
                    .map_err(|()| timed_out(&format!("read {path}"), STALL_TIMEOUT))?;
                    for (off, reply) in replies {
                        let got = reply.map_err(|e| failed(&format!("read {path}"), e))?;
                        plan.reply(off, got.map(BytesMut::freeze))
                            .with_context(|| format!("cannot read {path}"))?;
                    }
                    while let Some(bytes) = plan.take() {
                        sink(&bytes)?;
                        done += bytes.len() as u64;
                        progress(done);
                    }
                }
            };
            let result = read.await;
            // Requests still out hold clones of the handle: drop them first, or the close below
            // (sent only by the last clone) never goes out.
            drop(flight);
            let _ = within(Duration::from_secs(5), file.close()).await;
            result
        })
    }

    /// 3a426b6's `read_with`, kept to show what V5 fixes: one 256 KiB request at a time through
    /// the crate's cursor, which moves by the length asked.
    #[cfg(test)]
    pub(crate) fn read_through_cursor(&mut self, path: &str) -> Result<Vec<u8>> {
        let (rt, sftp, _) = self.parts();
        rt.block_on(async {
            let mut file = sftp.open(path).await?;
            let mut out = Vec::new();
            while let Some(bytes) = file
                .read(CHUNK as u32, BytesMut::with_capacity(CHUNK))
                .await?
            {
                out.extend_from_slice(&bytes);
            }
            let _ = file.close().await;
            Ok(out)
        })
    }
}

/// Where OpenSSH installs its SFTP server (macOS, Debian/Ubuntu, Fedora, Arch).
#[cfg(test)]
const SFTP_SERVERS: [&str; 4] = [
    "/usr/libexec/sftp-server",
    "/usr/lib/openssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
];

/// What the test proxy between sopen and the local `sftp-server` does (06 §2, V5): it cuts every
/// `SSH_FXP_DATA` payload to `clip` bytes, as a server with a lower read limit would answer (and
/// OpenSSH's own never does); holds every reply back while the latch `hold` is set (a link gone
/// quiet); applies [`Rules`] to the replies of particular requests; and logs every packet it
/// passes.
#[cfg(test)]
#[derive(Default, Clone)]
pub(crate) struct Proxy {
    pub clip: Option<usize>,
    pub hold: Arc<std::sync::atomic::AtomicBool>,
    pub rules: Arc<std::sync::Mutex<Rules>>,
    pub wire: Arc<std::sync::Mutex<Vec<Wired>>>,
    /// Request id → what happens to its reply, marked as the request passes (the proxy's own).
    pub marked: Arc<std::sync::Mutex<std::collections::HashMap<u32, Rule>>>,
    /// The connection is cut: both its ends, and the server.
    pub cut: Arc<tokio::sync::Notify>,
    /// The session closed its end (the proxy's own).
    pub ended: Arc<std::sync::atomic::AtomicBool>,
    /// File bytes that crossed the wire: the payloads of the `SSH_FXP_DATA` replies passed to
    /// sopen, and of the `SSH_FXP_WRITE` requests passed to the server (07 §12's byte counts).
    pub data: Arc<std::sync::atomic::AtomicU64>,
    pub written: Arc<std::sync::atomic::AtomicU64>,
}

/// Sets its flag when dropped: the proxy's requests loop has ended.
#[cfg(test)]
struct Ended(Arc<std::sync::atomic::AtomicBool>);

#[cfg(test)]
impl Drop for Ended {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Replies the proxy changes, chosen by their requests.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Rules {
    /// The replies to reads at these offsets never pass.
    pub withhold: Vec<u64>,
    /// Reads at these offsets are answered with a DATA of zero bytes.
    pub empty: Vec<u64>,
    /// The next request of this packet type is answered `SSH_FX_FAILURE`.
    pub fail: Option<u8>,
    /// The replies to requests of this packet type never pass, but the first few.
    pub mute: Option<(u8, usize)>,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(crate) enum Rule {
    Withhold,
    Empty,
    Fail,
}

/// One packet as the proxy passed it: a request from sopen or a reply from the server, its SFTP
/// packet type and, for a read, its offset and length.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wired {
    pub reply: bool,
    pub kind: u8,
    pub read: Option<(u64, u32)>,
}

#[cfg(test)]
impl Wired {
    pub const OPEN: u8 = 3;
    pub const CLOSE: u8 = 4;
    pub const READ: u8 = 5;
    pub const WRITE: u8 = 6;
    pub const FSTAT: u8 = 8;
    pub const STAT: u8 = 17;
    pub const STATUS: u8 = 101;
    pub const DATA: u8 = 103;
}

/// One SFTP packet from `from`, whole: its 4-byte length, then that many bytes. `None` at the end.
#[cfg(test)]
async fn packet<R: tokio::io::AsyncRead + Unpin>(from: &mut R) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut len = [0u8; 4];
    from.read_exact(&mut len).await.ok()?;
    let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
    from.read_exact(&mut body).await.ok()?;
    Some(body)
}

#[cfg(test)]
fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes(b[..4].try_into().unwrap())
}

#[cfg(test)]
async fn send_packet<W: tokio::io::AsyncWrite + Unpin>(to: &mut W, body: &[u8]) -> Option<()> {
    use tokio::io::AsyncWriteExt;
    to.write_all(&(body.len() as u32).to_be_bytes())
        .await
        .ok()?;
    to.write_all(body).await.ok()?;
    to.flush().await.ok()
}

#[cfg(test)]
impl Proxy {
    /// Requests from sopen to the server, logged and passed on unchanged.
    async fn requests<R, W>(self, mut from: R, mut to: W)
    where
        R: tokio::io::AsyncRead + Unpin,
        W: tokio::io::AsyncWrite + Unpin,
    {
        // The session gone: the replies stop waiting behind the latch, and the server ends.
        let _gone = Ended(self.ended.clone());
        while let Some(body) = packet(&mut from).await {
            // READ: type, id, handle (a string), offset, length.
            let read = (body.first() == Some(&Wired::READ)).then(|| {
                let handle = be32(&body[5..]) as usize;
                let at = 9 + handle;
                let off = u64::from_be_bytes(body[at..at + 8].try_into().unwrap());
                (off, be32(&body[at + 8..]))
            });
            self.wire.lock().unwrap().push(Wired {
                reply: false,
                kind: body[0],
                read,
            });
            // WRITE: type, id, handle (a string), offset, data (a string).
            if body.first() == Some(&Wired::WRITE) {
                let at = 9 + be32(&body[5..]) as usize;
                let len = be32(&body[at + 8..]) as u64;
                self.written
                    .fetch_add(len, std::sync::atomic::Ordering::Relaxed);
            }
            let rule = {
                let mut rules = self.rules.lock().unwrap();
                match read {
                    Some((off, _)) if rules.withhold.contains(&off) => Some(Rule::Withhold),
                    Some((off, _)) if rules.empty.contains(&off) => Some(Rule::Empty),
                    _ if rules.fail == Some(body[0]) => rules.fail.take().map(|_| Rule::Fail),
                    _ => match &mut rules.mute {
                        Some((kind, 0)) if *kind == body[0] => Some(Rule::Withhold),
                        Some((kind, passing)) if *kind == body[0] => {
                            *passing -= 1;
                            None
                        }
                        _ => None,
                    },
                }
            };
            if let Some(rule) = rule {
                self.marked.lock().unwrap().insert(be32(&body[1..]), rule);
            }
            if send_packet(&mut to, &body).await.is_none() {
                return;
            }
        }
    }

    /// Replies from the server to sopen: a DATA payload over `clip` is cut to it.
    async fn replies<R, W>(self, mut from: R, mut to: W)
    where
        R: tokio::io::AsyncRead + Unpin,
        W: tokio::io::AsyncWrite + Unpin,
    {
        const VERSION: u8 = 2;
        while let Some(mut body) = packet(&mut from).await {
            while self.hold.load(std::sync::atomic::Ordering::Relaxed) {
                if self.ended.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            // Every reply but VERSION carries its request's id.
            let rule = match body[0] {
                VERSION => None,
                _ => self.marked.lock().unwrap().remove(&be32(&body[1..])),
            };
            match rule {
                Some(Rule::Withhold) => continue,
                Some(Rule::Empty) if body[0] == Wired::DATA => {
                    body.truncate(9);
                    body[5..9].copy_from_slice(&0u32.to_be_bytes());
                }
                Some(Rule::Fail) => {
                    // STATUS: type, id, code (4 = SSH_FX_FAILURE), message, language.
                    let id = body[1..5].to_vec();
                    let msg = b"failed by the test proxy";
                    body = vec![Wired::STATUS];
                    body.extend(id);
                    body.extend(4u32.to_be_bytes());
                    body.extend((msg.len() as u32).to_be_bytes());
                    body.extend(msg);
                    body.extend(0u32.to_be_bytes());
                }
                _ => {}
            }
            self.wire.lock().unwrap().push(Wired {
                reply: true,
                kind: body[0],
                read: None,
            });
            // DATA: type, id, data (a string).
            if let (Some(&Wired::DATA), Some(clip)) = (body.first(), self.clip) {
                let len = be32(&body[5..]) as usize;
                if len > clip {
                    body.truncate(9 + clip);
                    body[5..9].copy_from_slice(&(clip as u32).to_be_bytes());
                }
            }
            if body.first() == Some(&Wired::DATA) {
                let len = be32(&body[5..]) as u64;
                self.data
                    .fetch_add(len, std::sync::atomic::Ordering::Relaxed);
            }
            if send_packet(&mut to, &body).await.is_none() {
                return;
            }
        }
    }
}

#[cfg(test)]
impl SftpRemote {
    /// SFTP to this machine's own `sftp-server`, run as a child over pipes: a real server's
    /// replies (readdir attributes, extensions) without ssh or a network. `None`, with a note,
    /// where OpenSSH's server is not installed — a failure instead when
    /// `SOPEN_REQUIRE_SFTP_SERVER` is set (CI installs it).
    pub(crate) fn local_server() -> Option<Self> {
        Self::local_server_with(None)
    }

    /// [`SftpRemote::local_server`], with the session's bytes passing through `proxy`.
    pub(crate) fn local_server_with(proxy: Option<Proxy>) -> Option<Self> {
        Self::local_server_run(proxy, &[], None)
    }

    /// [`SftpRemote::local_server`] with `args` for the server (`-P copy-data` to refuse a
    /// request) and, with `log`, its log (`-e -l INFO`: one line per request, as OpenSSH words
    /// it) written to that file — the request log 04 §8 checks for `posix-rename`.
    /// Tests: the `chunk`th write of every upload from now on fails (counted from 1).
    pub(crate) fn fail_chunk(&mut self, chunk: usize) {
        self.fail_chunk = Some(chunk);
    }

    pub(crate) fn local_server_args(args: &[&str], log: Option<&Path>) -> Option<Self> {
        Self::local_server_run(None, args, log)
    }

    /// The one way a test's server is started: see [`SftpRemote::local_server`],
    /// [`SftpRemote::local_server_with`] and [`SftpRemote::local_server_args`].
    fn local_server_run(proxy: Option<Proxy>, args: &[&str], log: Option<&Path>) -> Option<Self> {
        // `SOPEN_TEST_HIDE_SFTP_SERVER` makes the server look absent: the receipt that every test
        // needing it fails under `SOPEN_REQUIRE_SFTP_SERVER`, rather than passing as a skip.
        let hidden = std::env::var_os("SOPEN_TEST_HIDE_SFTP_SERVER").is_some();
        let found = SFTP_SERVERS
            .iter()
            .find(|p| !hidden && Path::new(p).exists());
        let Some(server) = found else {
            let missing = format!("no sftp-server on this machine ({SFTP_SERVERS:?})");
            if std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_some() {
                panic!("SOPEN_REQUIRE_SFTP_SERVER is set but {missing}");
            }
            eprintln!("skipping: {missing}");
            return None;
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let log = log.map(Path::to_path_buf);
        let spawn = move |server: &str| {
            let mut cmd = tokio::process::Command::new(server);
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .kill_on_drop(true);
            if let Some(log) = &log {
                cmd.args(["-e", "-l", "INFO"])
                    .stderr(Stdio::from(std::fs::File::create(log).unwrap()));
            }
            // After the log's: a test's own `-l DEBUG1` wins.
            cmd.args(&args);
            cmd.spawn().unwrap()
        };
        let writes = Arc::new(Writes::default());
        let sftp = match proxy {
            None => rt.block_on(async {
                let mut child = spawn(server);
                let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
                // The child lives as long as the session (and is killed with it).
                let keep = openssh_sftp_client::SftpAuxiliaryData::Boxed(Box::new(
                    std::sync::Mutex::new(child),
                ));
                let stdin = Counted::new(stdin, writes.clone());
                Sftp::new_with_auxiliary(stdin, stdout, SftpOptions::default(), keep)
                    .await
                    .unwrap()
            }),
            Some(proxy) => {
                // The proxy and the server run on a thread and runtime of their own, as a remote
                // does: what the session writes reaches them whether or not anything drives the
                // session's runtime. In-memory pipes join the two.
                let (to_proxy, from_sopen) = tokio::io::duplex(1 << 20);
                let (to_sopen, from_proxy) = tokio::io::duplex(1 << 20);
                let server = server.to_string();
                std::thread::spawn(move || {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    rt.block_on(async move {
                        let mut child = spawn(&server);
                        let (stdin, stdout) =
                            (child.stdin.take().unwrap(), child.stdout.take().unwrap());
                        let requests = tokio::spawn(proxy.clone().requests(from_sopen, stdin));
                        let replies = tokio::spawn(proxy.clone().replies(stdout, to_sopen));
                        let ends = [requests.abort_handle(), replies.abort_handle()];
                        tokio::spawn(async move {
                            proxy.cut.notified().await;
                            ends.iter().for_each(|end| end.abort());
                        });
                        let _ = replies.await;
                        let _ = requests.await;
                        drop(child);
                    })
                });
                rt.block_on(Sftp::new_with_auxiliary(
                    Counted::new(to_proxy, writes.clone()),
                    from_proxy,
                    SftpOptions::default(),
                    openssh_sftp_client::SftpAuxiliaryData::None,
                ))
                .unwrap()
            }
        };
        let fs = sftp.fs();
        Some(Self {
            rt: Some(rt),
            sftp: Some(sftp),
            fs: Some(fs),
            writes,
            // No second channel unless a test gives one (`SftpRemote::with_local_plain`).
            plain: rename::Slot::none(),
            stats: 0,
            fail_chunk: None,
        })
    }

    /// What this session's request pipe has taken, with its test gate.
    pub(crate) fn writes(&self) -> Arc<Writes> {
        self.writes.clone()
    }

    /// Stat requests this connection made so far (counted where sopen sends them, in
    /// `stat_path`: an application-level count, not the server's).
    pub(crate) fn stats(&self) -> u64 {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state dir (ssh control sockets) is this account's own private directory: created
    /// 0700; an existing one of ours with group/other access is made 0700 through its own
    /// descriptor; a symlink or a non-directory there is refused — and nothing is changed
    /// through it.
    #[test]
    fn the_state_dir_is_ours_and_private_or_refused() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let tmp = tempfile::tempdir().unwrap();
        let fresh = tmp.path().join("new/state");
        create_private_dir(&fresh).unwrap();
        assert_eq!(mode(&fresh), 0o700);

        let open = tmp.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        create_private_dir(&open).unwrap();
        assert_eq!(mode(&open), 0o700);

        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        let err = format!("{:#}", create_private_dir(&link).unwrap_err());
        assert!(err.contains("is a symlink"), "{err}");
        assert!(err.contains("SOPEN_STATE_DIR"), "{err}");
        assert_eq!(mode(&elsewhere), 0o755, "nothing changed through the link");

        let file = tmp.path().join("file");
        std::fs::write(&file, "").unwrap();
        let err = format!("{:#}", create_private_dir(&file).unwrap_err());
        assert!(err.contains("is not a directory"), "{err}");

        // A directory swapped for a symlink between the check and the open: the open does not
        // follow it, and nothing is changed through it.
        let swapped = tmp.path().join("swapped");
        std::fs::create_dir(&swapped).unwrap();
        let err = create_private_dir_with(&swapped, &mut || {
            std::fs::remove_dir(&swapped).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &swapped).unwrap();
        })
        .unwrap_err();
        let err = format!("{err:#}");
        assert!(err.contains("is a symlink"), "{err}");
        assert_eq!(mode(&elsewhere), 0o755, "nothing changed through the link");

        // A directory owned by another account is refused too ("is owned by uid …"); making
        // one needs root, so that case has no test here.
    }

    #[test]
    fn ssh_g_parsing_and_master_options() {
        let out = "user me\nhostname box\ncontrolpath /s/cm-abc\nconnecttimeout none\n\
                   serveraliveinterval 0\n";
        let config = parse_ssh_g(out).unwrap();
        assert_eq!(config.control_path, PathBuf::from("/s/cm-abc"));
        assert!(!config.connect_timeout_set);
        let opts = master_options(&config).join(" ");
        assert_eq!(
            opts,
            "-o ControlMaster=auto -o ControlPersist=60s -o ServerAliveInterval=10 \
             -o ServerAliveCountMax=3 -o ConnectTimeout=15"
        );

        let set = parse_ssh_g("controlpath /s/x\nconnecttimeout 60\n").unwrap();
        assert!(set.connect_timeout_set);
        assert!(!master_options(&set).join(" ").contains("ConnectTimeout"));
        assert!(parse_ssh_g("hostname box\n").is_err());

        // `--target` runs its command over the same master, with the same options.
        let args = connection_args_for(&config);
        assert_eq!(
            args[..2],
            [OsString::from("-S"), OsString::from("/s/cm-abc")]
        );
        assert_eq!(
            args[2..],
            master_options(&config)
                .into_iter()
                .map(OsString::from)
                .collect::<Vec<_>>()[..]
        );
    }

    /// A stream of `0, 1, …` whose items come after the given delays.
    struct Delayed {
        delays: std::collections::VecDeque<Duration>,
        sleep: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
        next: u32,
    }

    impl Delayed {
        fn new(delays: &[u64]) -> Self {
            Self {
                delays: delays.iter().map(|&ms| Duration::from_millis(ms)).collect(),
                sleep: None,
                next: 0,
            }
        }
    }

    impl futures_core::Stream for Delayed {
        type Item = u32;
        fn poll_next(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<u32>> {
            use std::task::Poll;
            if self.sleep.is_none() {
                let Some(d) = self.delays.pop_front() else {
                    return Poll::Ready(None);
                };
                self.sleep = Some(Box::pin(tokio::time::sleep(d)));
            }
            match self.sleep.as_mut().unwrap().as_mut().poll(cx) {
                Poll::Ready(()) => {
                    self.sleep = None;
                    self.next += 1;
                    Poll::Ready(Some(self.next - 1))
                }
                Poll::Pending => Poll::Pending,
            }
        }
    }

    /// A listing's timeout is per reply, not for the whole listing: a server that answers every
    /// READDIR within the limit is never cut off however long the folder takes; one that stops
    /// answering is.
    #[test]
    fn a_listing_times_out_per_reply_not_as_a_whole() {
        // Paused time: the clock moves only when every task waits, so the 400 ms reply and the
        // 150 ms limit are ordered by their deadlines, never by how late this thread runs.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        let limit = Duration::from_millis(150);
        // Eight replies 50 ms apart: 400 ms in all, each well within the limit.
        let got = rt.block_on(each_within(Delayed::new(&[50; 8]), limit));
        assert_eq!(got, Ok((0..8).collect::<Vec<_>>()));
        // A reply that never comes in time.
        let got = rt.block_on(each_within(Delayed::new(&[50, 50, 400, 50]), limit));
        assert_eq!(got, Err(()));
    }

    #[test]
    fn timeouts_fire_and_name_the_request() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let never = std::future::pending::<()>();
        let got = rt.block_on(within(Duration::from_millis(10), never));
        assert_eq!(got, Err(()));
        let ready = rt.block_on(within(Duration::from_secs(1), async { 7 }));
        assert_eq!(ready, Ok(7));
        let e = timed_out("stat /x", META_TIMEOUT);
        assert_eq!(e.to_string(), "stat /x: no reply from the server in 30s");
        assert!(super::super::is_outcome_unknown(&unknown("rename a to b")));
    }

    /// 06 §6, through the start itself: a subsystem child that writes sshd's refusal to its
    /// stderr and ends without speaking SFTP — what the local `ssh` does when the server
    /// refuses the session — makes the start fail with an error that carries those words, on
    /// one line, so the routes recognise it and say 06 §6's line.
    #[test]
    fn a_refused_session_reaches_the_starts_error() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _within = rt.enter();
        let mut child = tokio::process::Command::new("sh")
            .args([
                "-c",
                "echo 'mux_client_request_session: session request failed: Session open \
                 refused by peer' >&2; echo 'ControlSocket already exists' >&2; exit 255",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let listening = listen(child.stderr.take().unwrap());
        assert!(listening.is_some(), "the stderr is listened to");
        let exited =
            move || Some(async move { child.wait().await.map_err(openssh::Error::Remote) });
        let keep = openssh_sftp_client::SftpAuxiliaryData::None;
        let started = rt.block_on(start_on(
            stdin,
            stdout,
            listening,
            keep,
            exited,
            Arc::new(Writes::default()),
        ));
        let Err(e) = started else {
            panic!("no SFTP was spoken")
        };
        let text = format!("{e:#}");
        assert!(
            text.contains(
                "ssh said: mux_client_request_session: session request failed: \
                           Session open refused by peer ControlSocket already exists"
            ),
            "{text}"
        );
        assert!(text.contains("exit status: 255"), "{text}");
        assert!(!text.contains('\n'), "one line: {text:?}");
        assert!(crate::stream::session_refused(&text), "{text}");
        assert_eq!(crate::stream::explain(&e), crate::stream::SESSION_REFUSED);
    }

    /// The listener does not outlive its session: a real session (this machine's
    /// `sftp-server`, started as production starts one — through [`start_on`], its stderr
    /// listened to, the child kept as the session's own and not killed on drop) is used, then
    /// dropped, and the listener's thread has ended within the close's own bound (5 s): the
    /// session's close ends the child, which closes the pipe the thread reads.
    #[test]
    fn the_stderr_listener_ends_when_its_session_is_dropped() {
        // The skip, or the failure under SOPEN_REQUIRE_SFTP_SERVER, is `local_server`'s.
        if SftpRemote::local_server().is_none() {
            return;
        }
        let server = SFTP_SERVERS
            .iter()
            .find(|p| Path::new(p).exists())
            .expect("found above");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let writes = Arc::new(Writes::default());
        let (sftp, ended) = rt.block_on(async {
            let mut child = tokio::process::Command::new(server)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
            let listening = listen(child.stderr.take().unwrap()).expect("listened to");
            // What the test keeps of the listener: whether its thread has ended.
            let alive = Arc::downgrade(&listening.said);
            let ended = move || alive.strong_count() == 0;
            let keep = openssh_sftp_client::SftpAuxiliaryData::Boxed(Box::new(
                std::sync::Mutex::new(child),
            ));
            let none = || None::<std::future::Ready<_>>;
            let sftp = start_on(stdin, stdout, Some(listening), keep, none, writes.clone())
                .await
                .unwrap();
            (sftp, ended)
        });
        let fs = sftp.fs();
        let mut session = SftpRemote {
            rt: Some(rt),
            sftp: Some(sftp),
            fs: Some(fs),
            writes,
            plain: rename::Slot::none(),
            stats: 0,
            fail_chunk: None,
        };
        assert!(session.stat("/").unwrap().is_dir, "a working session");
        assert!(!ended(), "listening while the session lives");
        let dropped = std::time::Instant::now();
        drop(session);
        while !ended() {
            assert!(
                dropped.elapsed() < Duration::from_secs(5),
                "the listener outlived its session"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The stderr is drained whatever the session's runtime does: a child that writes far more
    /// than a pipe holds (1 MiB; a pipe takes 64 KiB) while nothing drives any runtime is not
    /// held up by it — it runs to its end — and only the last bytes are kept, on one line. An
    /// `ssh` that said nothing adds nothing.
    #[test]
    fn stderr_is_drained_while_the_runtime_is_parked() {
        let mut child = std::process::Command::new("sh")
            .args([
                "-c",
                "i=0; while [ $i -lt 1024 ]; do printf '%01023d\\n' 0 >&2; i=$((i+1)); done; \
                 echo 'the last words' >&2",
            ])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let listening = listen(child.stderr.take().unwrap()).expect("listened to");
        // No runtime exists here at all: only the listener's thread can empty the pipe.
        let started = std::time::Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the child is stuck on a full stderr pipe"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(status.success());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let kept = rt
            .block_on(listening.heard(Duration::from_secs(10)))
            .text()
            .unwrap();
        assert!(listening.thread.is_finished(), "read to its end");
        assert!(kept.len() <= SAID_MAX, "{}", kept.len());
        assert!(
            kept.ends_with("0 the last words"),
            "{}",
            &kept[kept.len() - 30..]
        );
        let failed = || anyhow!("cannot start sftp: unexpected end of file");
        assert_eq!(
            with_said(failed(), &Said::default()).to_string(),
            failed().to_string()
        );
    }

    /// A failed start says how the sftp subsystem ended (the crate's session task did): a real
    /// child that exits non-zero gives its status, `openssh`'s view of an exit (127) its words; a
    /// clean exit or none in time adds nothing, and the wait ends at its bound.
    #[test]
    fn a_failed_start_says_how_the_subsystem_ended() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // The children are tokio's, spawned within this runtime.
        let _within = rt.enter();
        let failed = || anyhow!("cannot start sftp: unexpected end of file");
        let exits = |code: u32| {
            let mut child = tokio::process::Command::new("sh")
                .args(["-c", &format!("exit {code}")])
                .spawn()
                .unwrap();
            async move { child.wait().await.map_err(openssh::Error::Remote) }
        };
        let limit = Duration::from_secs(30);
        let e = rt.block_on(startup_failure(failed(), Some(exits(3)), limit));
        let msg = format!("{e:#}");
        assert!(
            msg.starts_with("cannot start sftp: unexpected end of file"),
            "{msg}"
        );
        assert!(
            msg.contains("the sftp subsystem exited with exit status: 3"),
            "{msg}"
        );

        let not_found = async {
            Err::<std::process::ExitStatus, _>(openssh::Error::Remote(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "remote command not found",
            )))
        };
        let e = rt.block_on(startup_failure(failed(), Some(not_found), limit));
        let msg = format!("{e:#}");
        assert!(
            msg.contains("the remote command could not be executed"),
            "{msg}"
        );
        assert!(msg.contains("remote command not found"), "{msg}");

        let e = rt.block_on(startup_failure(failed(), Some(exits(0)), limit));
        assert_eq!(
            format!("{e:#}"),
            "cannot start sftp: unexpected end of file"
        );
        let none: Option<std::future::Ready<_>> = None;
        let e = rt.block_on(startup_failure(failed(), none, limit));
        assert_eq!(
            format!("{e:#}"),
            "cannot start sftp: unexpected end of file"
        );

        // A subsystem that does not exit: the wait ends at its bound, adding nothing.
        let paused = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        let never = std::future::pending::<std::result::Result<std::process::ExitStatus, _>>();
        let e = paused.block_on(startup_failure(failed(), Some(never), STARTUP_EXIT_WAIT));
        assert_eq!(
            format!("{e:#}"),
            "cannot start sftp: unexpected end of file"
        );
    }

    fn lost() -> SftpErr {
        SftpErr::IOError(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "connection closed",
        ))
    }

    /// A transport failure after the request went out proves nothing about the remote.
    #[test]
    fn f2_transport_errors_after_sending_are_outcome_unknown() {
        let e = changed("rename /a to /b", Ok(Err(lost()))).unwrap_err();
        assert!(super::super::is_outcome_unknown(&e), "{e:#}");
        assert!(e.to_string().contains("reply lost"), "{e}");
        for other in [
            SftpErr::BackgroundTaskFailure(&"read task failed"),
            SftpErr::IOError(std::io::ErrorKind::UnexpectedEof.into()),
        ] {
            assert!(!answered(&other), "{other}");
        }
        let create = failed_create("/d/.a.sopen-0", lost());
        assert_eq!(create.created, Created::Unknown);
        assert!(super::super::is_outcome_unknown(&create.error));
    }

    /// Only a status reply (or an extension never sent) proves the request did not happen.
    #[test]
    fn f2_status_replies_prove_nothing_happened() {
        let refused = SftpErr::UnsupportedExtension(&"hardlink");
        assert!(answered(&refused));
        let e = changed("link /a to /b", Ok(Err(refused))).unwrap_err();
        assert!(!super::super::is_outcome_unknown(&e), "{e:#}");
        // SSH_FX_FAILURE as the server sends it (the message type is only deserializable).
        let msg: openssh_sftp_client::error::SftpErrMsg =
            serde_json::from_str(r#"["file exists", "en"]"#).unwrap();
        let status = SftpErr::SftpError(SftpErrorKind::Failure, msg);
        assert!(answered(&status));
        let create = failed_create("/d/out.mp4", status);
        assert_eq!(create.created, Created::No);
        assert!(!super::super::is_outcome_unknown(&create.error));
        assert!(create
            .error
            .to_string()
            .starts_with("cannot create /d/out.mp4"));
    }
}
