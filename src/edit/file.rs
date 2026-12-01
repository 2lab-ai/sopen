//! The editor's file (`.prd/12-editor.md` §7.4, §9; ED-save): the whole read and its baseline,
//! Save by §9.1's steps, its conflicts and Overwrite, Save copy and Save As, and the journal that
//! keeps the edits until they are saved (§9.5). Screen-free: what a Save did comes back as
//! [`Saved`], which ED-layout turns into §9.3, and the prompts are ED-dialogs'.
//!
//! - **The read** ([`read_local`], [`read_stream`]) holds the file whole (at most
//!   [`HASH_CHECK_MAX`], E13) as the buffer's [`Original`], hashing it on the way. Its
//!   [`Baseline`] is what every Save checks the file against: the size, mtime and SHA-256, and
//!   for a local file its device and inode. A local path is read as the opening names it — its
//!   real path, through any link (`realpath`, as every opening's `abs` is).
//! - **Save** ([`Session::save`]): refused where the server cannot replace a file in one step;
//!   a Save of this session that was cut off reconciled first (07 §3.1); the session's first Save
//!   backs the original up — a hard link of the journal's `original`, else a copy; the pieces
//!   staged in `.edits`, hashed; then [`RemoteFs::replace_guarded`] (E32), each of its steps
//!   recorded in the journal's `save` intent before the request that follows it. Landed, the
//!   staged bytes are the next baseline and the undo stack is marked saved; the journal stays,
//!   its next generation against the new baseline (§9.5: one journal per editing session).
//! - **A change** found before anything is replaced is [`Saved::Conflict`]: nothing written
//!   over the file, the staged copy kept and named. [`Session::overwrite`] (E23) reads the file
//!   again into the backup folder and replaces it as a second guarded replace against that read.
//! - **The journal** ([`Session::keep`]) is created at the first edit. Its `original` is written
//!   once on a worker, and no generation is published before it is durable (`keeping…`); with no
//!   room for it nothing is kept (`NOT kept on disk`). The add buffer goes into `add-<n>` chunks,
//!   each written once. A re-read ([`Session::reread`]) writes the new original, generation `k`.
//! - **Restore** ([`restore`]) rebuilds the buffer from the journal alone — the original it was
//!   made on, the chunks, the pieces — and never applies a piece to the file; a file changed since
//!   makes the next Save ask. Whatever can refuse it is checked before anything is changed: a
//!   journal refused is left as it was, its cut-off Save unsettled. Restore and [`discard`] take
//!   an Esc ([`Stop`], ED-progress): every read before their first change stops at its next
//!   chunk, and the journal is handed back as a refusal hands it; from the settle on they run to
//!   their end.
//! - **A Save that did not land** is a typed [`NotSaved`]: its line, and the temp a stopped or
//!   failed replace could not remove beside the file.
//! - **A new file** ([`Session::new_file`], ED-new): a file here that is not there yet, its
//!   baseline [`Baseline::absent`]. Its first Save creates it (`Session::create`): a temp made
//!   exclusively beside it and moved to its name by [`RemoteFs::move_new`], never over anything —
//!   a name taken meanwhile is the conflict — and no backup, ever, for there is no original. A
//!   new file's journal restores as a new file's session.

use super::buffer::{Buffer, Original, Span};
use super::ops::{Doubt, Editor};
use crate::encoding::Encoding;
use crate::gui::binary::{SaveError, SavedTo};
use crate::journal::{
    self, FileStat, Guarded, Journal, Keep, Kind, OriginalRef, Orphan, Other, Plan, PostEvidence,
    Reconciled, Route, Seen, Sha, Snapshot, Temp, TextEdits, TextPiece,
};
use crate::remote::{
    self, FileId, Fingerprint, Guard, Hashing, RemoteFs, Replaced, Stat, Step, Unguarded,
    WriteOutcome, HASH_CHECK_MAX,
};
use anyhow::{anyhow, bail, Context as _, Result};
use std::collections::BTreeSet;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::SystemTime;

/// Why Save cannot replace the file on this server (§9.1 step 1): Save copy still works.
pub const CANNOT_REPLACE: &str = "this server cannot replace a file in one step (no \
     posix-rename@openssh.com) — Save copy writes the edit next to it instead";

/// What a Save checks the file against (12 §3): the size, mtime and SHA-256 of the bytes read
/// (or staged by the last Save), and for a local file its device and inode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Baseline {
    pub size: u64,
    pub mtime: SystemTime,
    pub sha256: Sha,
    pub id: Option<FileId>,
}

impl Baseline {
    /// A file that is not there yet (ED-new): no bytes, the epoch for its time and no device and
    /// inode — what a new file's journal is against until its first Save makes it.
    pub fn absent() -> Baseline {
        Baseline {
            size: 0,
            mtime: std::time::UNIX_EPOCH,
            sha256: journal::sha256(&[]),
            id: None,
        }
    }

    fn of(stat: &Stat, sha256: Sha, id: Option<FileId>) -> Baseline {
        Baseline {
            size: stat.size,
            mtime: stat.mtime,
            sha256,
            id,
        }
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint {
            size: self.size,
            mtime: self.mtime,
            sha256: Some(self.sha256),
        }
    }
}

/// The whole read (§7.4): the file's path, its bytes as the buffer's original, its baseline.
pub struct Read {
    pub path: String,
    pub original: Original,
    pub baseline: Baseline,
}

fn too_big(path: &str) -> anyhow::Error {
    anyhow!("{path} is over 256 MiB: the editor reads files of at most 256 MiB")
}

/// Bytes read whole, hashed on the way, `progress` told `(done, total)`; [`remote::Cancelled`]
/// once `cancel` is set (Esc goes back to viewing).
fn read_whole(
    src: &mut dyn std::io::Read,
    total: u64,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Sha)> {
    let mut bytes = Vec::with_capacity(total.min(HASH_CHECK_MAX) as usize);
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!(remote::Cancelled);
        }
        let n = match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        bytes.extend_from_slice(&buf[..n]);
        if bytes.len() as u64 > HASH_CHECK_MAX {
            bail!("over 256 MiB");
        }
        progress(bytes.len() as u64, total);
    }
    let sha = journal::sha256(&bytes);
    Ok((bytes, sha))
}

/// Reads a local file whole for the editor (§7.4): through any link to the file it names, with
/// its SHA-256 taken on the way and its device and inode recorded for E32. Refused above 256 MiB,
/// and when the file changed while it was read.
pub fn read_local(
    path: &str,
    encoding: Encoding,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<Read> {
    use std::os::unix::fs::MetadataExt as _;
    let real = std::fs::canonicalize(path).with_context(|| format!("cannot open {path}"))?;
    let real = real
        .into_os_string()
        .into_string()
        .map_err(|p| anyhow!("{}: path is not valid UTF-8", p.to_string_lossy()))?;
    let mut file = std::fs::File::open(&real).with_context(|| format!("cannot open {real}"))?;
    let before = file.metadata()?;
    if !before.is_file() {
        bail!("{real} is not a regular file");
    }
    if before.len() > HASH_CHECK_MAX {
        return Err(too_big(&real));
    }
    let (bytes, sha) = read_whole(&mut file, before.len(), progress, cancel)
        .with_context(|| format!("cannot read {real}"))?;
    // The baseline is the bytes read: they, and the file after, are the size it had before.
    let after = std::fs::symlink_metadata(&real)?;
    let same = |m: &std::fs::Metadata| {
        (m.dev(), m.ino(), m.len(), m.modified().ok())
            == (
                before.dev(),
                before.ino(),
                before.len(),
                before.modified().ok(),
            )
    };
    if bytes.len() as u64 != before.len() || !same(&after) || !same(&file.metadata()?) {
        bail!("{real} changed while it was read; try again when it is quiet");
    }
    let stat = remote::stat_of(&before);
    let id = FileId {
        dev: before.dev(),
        ino: before.ino(),
    };
    Ok(Read {
        baseline: Baseline::of(&stat, sha, Some(id)),
        original: Original::new(bytes, encoding),
        path: real,
    })
}

/// Reads a file whole for the editor from a byte reader (§7.4): the opening's stream's `Bulk`
/// reader in the product, any reader in the tests. `at` is the opening's stat, the baseline with
/// the SHA-256 of the bytes read; a read of another size than `at`'s is refused.
pub fn read_stream(
    reader: &mut dyn std::io::Read,
    path: &str,
    at: Stat,
    encoding: Encoding,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<Read> {
    if at.size > HASH_CHECK_MAX {
        return Err(too_big(path));
    }
    let (bytes, sha) = read_whole(reader, at.size, progress, cancel)
        .with_context(|| format!("cannot read {path}"))?;
    if bytes.len() as u64 != at.size {
        bail!(
            "{path} changed while it was read ({} bytes, {} read); try again when it is quiet",
            at.size,
            bytes.len()
        );
    }
    Ok(Read {
        path: path.to_string(),
        original: Original::new(bytes, encoding),
        baseline: Baseline::of(&at, sha, None),
    })
}

/// What a Save did (§9.1, §9.2), for ED-layout's §9.3 and ED-dialogs' conflict dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    /// The file holds the document: `bytes` in `encoding`. `backup`: made by this Save (the
    /// session's first, or Overwrite's). `kept`: where another writer's version from the moment
    /// before is kept. `notes`: what the owner must hear, in order. `unguarded`: the guard this
    /// Save ran without; its line is in `notes` the first time for its filesystem or server.
    Written {
        file: String,
        bytes: u64,
        encoding: Encoding,
        backup: Option<PathBuf>,
        kept: Option<String>,
        unguarded: Option<Unguarded>,
        notes: Vec<String>,
    },
    /// The file changed since it was read: nothing was written over it. `line` names the change;
    /// `overwrite`: the file is still a regular file, so Overwrite is offered; the staged copy is
    /// kept at `staged`.
    Conflict {
        line: String,
        overwrite: bool,
        staged: PathBuf,
        notes: Vec<String>,
    },
    /// Nothing was written: this server cannot replace a file in one step. Save copy remains.
    CannotReplace(String),
    /// A Save of this session that was cut off had landed: found now, nothing written again.
    Found { notes: Vec<String> },
}

impl Saved {
    /// The result line (07 §10): `saved host:/abs · backup <path>`, then the notes.
    pub fn line(&self) -> String {
        match self {
            Saved::Written {
                file,
                backup,
                notes,
                ..
            } => {
                let mut line = format!("saved {file}");
                if let Some(backup) = backup {
                    line.push_str(&format!(" · backup {}", backup.display()));
                }
                for note in notes {
                    line.push_str(&format!("; {note}"));
                }
                line
            }
            Saved::Conflict { line, notes, .. } => {
                let mut out = line.clone();
                for note in notes {
                    out.push_str(&format!("; {note}"));
                }
                out
            }
            Saved::CannotReplace(line) => line.clone(),
            Saved::Found { notes } => notes.join("; "),
        }
    }
}

/// The line of an editor on a file that is not there yet (ED-new, 12 §11): said as it opens, and
/// by Restore of its journal while the file is still not there.
pub fn new_line(name: &str) -> String {
    format!("{name} is new — created at its first Save")
}

/// The guard's lines already said, by filesystem or server: each is said once (§9.1).
static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Whether `key`'s line is said now: the first time only.
fn first_time(key: String) -> bool {
    SAID.lock().unwrap_or_else(|p| p.into_inner()).insert(key)
}

/// A Save, Overwrite or Save copy that did not land, the edit kept (ED-progress): its line, as
/// [`failed`] words it, and — typed, so a Save Esc stopped is told from one that left something
/// behind without reading its words — every file of its own it made beside the file and could
/// not remove after: a temp, a link ([`Tracked`]).
#[derive(Debug)]
pub struct NotSaved {
    line: String,
    pub left: Vec<String>,
    /// Where the staged copy is kept, the line naming it: a Save that failed keeps it, and a
    /// stopped one too where it could not be removed.
    pub staged: Option<PathBuf>,
}

impl std::fmt::Display for NotSaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.line)
    }
}

impl std::error::Error for NotSaved {}

/// The one line for a write that failed, keeping the edit: a request with no reply is "outcome
/// unknown — check <path>", never "not saved" (as the image and hex windows say it). `staged`:
/// where the staged copy is kept (`None`: removed, a stopped Save's — the edits are in the
/// editor and the journal). `left`: what of its own it left beside the file
/// ([`NotSaved::left`]).
fn failed(e: &anyhow::Error, staged: Option<&Path>, left: Vec<String>) -> anyhow::Error {
    let kept = staged.map(|p| format!(" — your edit is at {}", p.display()));
    let kept = kept.unwrap_or_default();
    let line = match remote::outcome_unknown(e) {
        Some(unknown) => format!("{unknown}{kept} (cause: {})", e.root_cause()),
        None => format!("{e:#}; not saved{kept}"),
    };
    let staged = staged.map(Path::to_path_buf);
    anyhow::Error::new(NotSaved { line, left, staged })
}

/// A stopped Save's staged copy removed (the edits are in the editor and the journal): `None`
/// once it is gone; else where it stays, for the line to name.
fn drop_staged(staged: &Path) -> Option<&Path> {
    match std::fs::remove_file(staged) {
        Ok(()) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            crate::debug!("{}: {e}", staged.display());
            Some(staged)
        }
    }
}

/// What a new file's create ([`made_new`]) came to.
enum Made {
    /// The file is there, made by this Save: its stat and, here, its device and inode.
    Moved(Stat, Option<FileId>),
    /// Something took the name first: nothing was written over it, the temp is removed. What is
    /// there now.
    Taken(Option<Stat>),
}

/// The name a move refused because something is there (`EEXIST`, from the exclusive rename or
/// its hard link).
fn name_taken(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::AlreadyExists)
    }) || remote::ops::is_taken(e)
}

/// [`Session::create`]'s writes (ED-new): `staged` into `temp`, created exclusively beside
/// `target` with no file to take its mode from (0666 minus the umask), its upload checked against
/// what was staged (`up`), then moved to `target` without replacing anything. `observe` hears the
/// temp's name and, once it is whole, the step before the move (where Esc decides, as before a
/// replace); `stop` cuts the upload short. Any failure, and a name taken, removes the temp.
fn made_new(
    fs: &mut Tracked<'_>,
    staged: &Path,
    (temp, target): (&str, &str),
    up: &remote::Uploaded,
    observe: &mut dyn FnMut(&Guard<'_>, Option<&journal::SaveIntent>) -> Result<()>,
    stop: &AtomicBool,
) -> Result<Made> {
    observe(&Guard::Step(Step::Named { temp }), None)?;
    let stopped = || stop.load(Ordering::Relaxed);
    let uploaded = match fs.create_from_stoppable(staged, temp, None, &stopped) {
        Ok(uploaded) => uploaded,
        Err(e) => {
            if e.created != remote::Created::No {
                let _ = fs.remove(temp);
            }
            return Err(e.error);
        }
    };
    let whole = (|| -> Result<(Stat, Option<FileId>)> {
        if uploaded.sha256 != up.sha256 {
            bail!("the file written is not the bytes staged; nothing was created");
        }
        let stat = (fs.lstat_opt(temp)?).with_context(|| format!("{temp} went before its move"))?;
        let id = fs.file_id(temp)?.map(|(id, _)| id);
        observe(
            &Guard::Step(Step::Staged {
                temp,
                stat: &stat,
                uploaded: &uploaded,
            }),
            None,
        )?;
        Ok((stat, id))
    })();
    let (stat, id) = match whole {
        Ok(whole) => whole,
        Err(e) => {
            let _ = fs.remove(temp);
            return Err(e);
        }
    };
    match fs.move_new(temp, target) {
        Ok(()) => Ok(Made::Moved(stat, id)),
        Err(e) => {
            let _ = fs.remove(temp);
            match name_taken(&e) {
                true => Ok(Made::Taken(fs.lstat_opt(target).ok().flatten())),
                false => Err(e),
            }
        }
    }
}

/// The connection a Save's replace, or Save copy's publishing, runs on: every call passed on,
/// and the files of its own it makes beside the file — the temps it creates, the links it makes
/// — noted, so that one it then cannot remove is named ([`NotSaved::left`]): never a file of it
/// left unnamed (ED-progress).
struct Tracked<'a> {
    inner: &'a mut dyn RemoteFs,
    made: Vec<String>,
    left: Vec<String>,
}

impl<'a> Tracked<'a> {
    fn new(inner: &'a mut dyn RemoteFs) -> Self {
        Tracked {
            inner,
            made: Vec::new(),
            left: Vec::new(),
        }
    }

    fn made(&mut self, path: &str) {
        if !self.made.iter().any(|p| p == path) {
            self.made.push(path.to_string());
        }
    }

    /// `path` is no longer one of its own at that name (removed, renamed, moved aside).
    fn gone(&mut self, path: &str) {
        self.made.retain(|p| p != path);
        self.left.retain(|p| p != path);
    }

    /// What a create did: a file at `path` of its own unless the create said nothing was made.
    fn created<T>(
        &mut self,
        path: &str,
        got: std::result::Result<T, remote::CreateError>,
    ) -> std::result::Result<T, remote::CreateError> {
        if got.as_ref().is_ok()
            || got
                .as_ref()
                .is_err_and(|e| e.created != remote::Created::No)
        {
            self.made(path);
        }
        got
    }
}

impl remote::IntoBoxed for Tracked<'_> {
    fn into_boxed(self: Box<Self>) -> Box<dyn RemoteFs + Send> {
        unreachable!("a Save's connection is never handed over")
    }
}

impl RemoteFs for Tracked<'_> {
    fn stat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        self.inner.stat_opt(path)
    }
    fn lstat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        self.inner.lstat_opt(path)
    }
    fn realpath(&mut self, path: &str) -> Result<String> {
        self.inner.realpath(path)
    }
    fn read_head(&mut self, path: &str, max: usize) -> Result<Vec<u8>> {
        self.inner.read_head(path, max)
    }
    fn list_dir(&mut self, path: &str) -> Result<Vec<String>> {
        self.inner.list_dir(path)
    }
    fn list_entries(&mut self, path: &str) -> Result<Vec<remote::Entry>> {
        self.inner.list_entries(path)
    }
    fn free_space(&mut self, path: &str) -> Option<u64> {
        self.inner.free_space(path)
    }
    fn read_to(
        &mut self,
        path: &str,
        out: &mut dyn std::io::Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        self.inner.read_to(path, out, progress)
    }
    fn create_from(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<remote::Like>,
    ) -> std::result::Result<remote::Uploaded, remote::CreateError> {
        let got = self.inner.create_from(local, path, like);
        self.created(path, got)
    }
    fn create_from_stoppable(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<remote::Like>,
        stop: &dyn Fn() -> bool,
    ) -> std::result::Result<remote::Uploaded, remote::CreateError> {
        let got = self.inner.create_from_stoppable(local, path, like, stop);
        self.created(path, got)
    }
    fn set_mode(&mut self, path: &str, mode: u32) -> Result<()> {
        self.inner.set_mode(path, mode)
    }
    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        let got = self.inner.rename_over(from, to);
        if got.is_ok() {
            self.gone(from);
        }
        got
    }
    fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
        let got = self.inner.link_new(from, to);
        if got.is_ok() {
            self.made(to);
        }
        got
    }
    fn can_link(&self) -> bool {
        self.inner.can_link()
    }
    fn can_replace(&self) -> bool {
        self.inner.can_replace()
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        let got = self.inner.remove(path);
        match got {
            Ok(()) => self.gone(path),
            Err(_)
                if self.made.iter().any(|p| p == path) && !self.left.iter().any(|p| p == path) =>
            {
                self.left.push(path.to_string())
            }
            Err(_) => {}
        }
        got
    }
    fn hash_check_limit(&self) -> u64 {
        self.inner.hash_check_limit()
    }
    fn exchange(&mut self, a: &str, b: &str) -> Result<()> {
        self.inner.exchange(a, b)
    }
    fn file_id(&mut self, path: &str) -> Result<Option<(FileId, u64)>> {
        self.inner.file_id(path)
    }
    fn sync_dir(&mut self, dir: &str) -> Result<()> {
        self.inner.sync_dir(dir)
    }
    fn move_new(&mut self, from: &str, to: &str) -> Result<()> {
        let got = self.inner.move_new(from, to);
        if got.is_ok() {
            self.gone(from);
        }
        got
    }
    fn stat(&mut self, path: &str) -> Result<Stat> {
        self.inner.stat(path)
    }
    fn fetch(
        &mut self,
        remote: &str,
        local: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Stat> {
        self.inner.fetch(remote, local, progress)
    }
    fn fetch_cancellable(
        &mut self,
        remote: &str,
        local: &Path,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &AtomicBool,
    ) -> Result<Stat> {
        self.inner
            .fetch_cancellable(remote, local, progress, cancel)
    }
}

/// Fresh reads of the file through its connection, for the journal's checks (07 §3.1, §9.5);
/// with a stop flag (Restore's and Discard's reads before anything changes, ED-progress) each
/// read ends at its next chunk once it is set, failing with [`remote::Cancelled`].
struct Look<'a>(&'a mut dyn RemoteFs, Option<&'a AtomicBool>);

/// What a read writes into: the next chunk fails once `stop` is set, which ends the read (also
/// the editor's job's cut-short reads, ED-progress).
pub(crate) struct Until<'a, W> {
    inner: W,
    stop: Option<&'a AtomicBool>,
}

impl<'a, W> Until<'a, W> {
    pub(crate) fn new(inner: W, stop: Option<&'a AtomicBool>) -> Self {
        Until { inner, stop }
    }
}

impl<W: std::io::Write> std::io::Write for Until<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
            return Err(std::io::Error::other(remote::Cancelled));
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Copies `[offset, offset + len)` of what passes through.
struct Window<'a> {
    at: u64,
    from: u64,
    out: &'a mut Vec<u8>,
    len: usize,
}

impl std::io::Write for Window<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let (start, end) = (self.at, self.at + buf.len() as u64);
        self.at = end;
        let want_end = self.from + self.len as u64;
        let (a, b) = (start.max(self.from), end.min(want_end));
        if a < b {
            self.out
                .extend_from_slice(&buf[(a - start) as usize..(b - start) as usize]);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl journal::Inspect for Look<'_> {
    fn lstat(&mut self, path: &str) -> Result<Option<Stat>> {
        self.0.lstat_opt(path)
    }

    fn read_at(&mut self, path: &str, offset: u64, len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        let window = Window {
            at: 0,
            from: offset,
            out: &mut out,
            len,
        };
        let mut w = Until {
            inner: window,
            stop: self.1,
        };
        self.0.read_to(path, &mut w, &mut |_| {})?;
        Ok(out)
    }

    fn whole_sha256(&mut self, path: &str, size: u64) -> Result<Option<Sha>> {
        let mut sink = Hashing::new(std::io::sink());
        let mut until = Until {
            inner: &mut sink,
            stop: self.1,
        };
        self.0.read_to(path, &mut until, &mut |_| {})?;
        let read = sink.finish();
        Ok((read.size == size).then_some(read.sha256))
    }

    fn file_id(&mut self, path: &str) -> Result<Option<FileId>> {
        Ok(self.0.file_id(path)?.map(|(id, _)| id))
    }
}

/// Acts on a reconciliation (§9.1, 07 §3.1): a temp provably the cut-off Save's removed, the
/// other file — the version read — removed, or another writer's version kept beside the file
/// and named. What the owner must hear.
fn act(
    fs: &mut dyn RemoteFs,
    r: &Reconciled,
    target: &str,
    show: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut notes = Vec::new();
    match &r.temp {
        Temp::Remove(path) => {
            if let Err(e) = fs.remove(path) {
                notes.push(format!("{} could not be removed: {e:#}", show(path)));
            }
        }
        Temp::Keep { path, why } => notes.push(format!("{} is kept ({why})", show(path))),
        Temp::None | Temp::Gone(_) => {}
    }
    match &r.other {
        Other::Remove(path) => {
            if fs.remove(path).is_err() {
                notes.push(format!("remove {} by hand", show(path)));
            }
        }
        Other::Rename(path) => {
            let at = remote::keep_aside(fs, path, target, &mut |_| Ok(()))
                .unwrap_or_else(|_| path.clone());
            notes.push(format!("the other version is kept at {}", show(&at)));
        }
        Other::Kept(path) => notes.push(format!("the other version is kept at {}", show(path))),
        Other::Keep { path, why } => notes.push(format!("{} is kept ({why})", show(path))),
        Other::None | Other::Gone(_) => {}
    }
    notes
}

/// What a guarded replace told while it ran ([`Guard`]), as the Save records it.
#[derive(Default)]
struct Told {
    /// The `save` record was begun (phase `naming`).
    begun: bool,
    /// Beginning the record failed: it may be on disk, and nothing was sent.
    unrecorded: bool,
    staged: Option<Stat>,
    renamed: bool,
    /// The temp this replace made and could not remove ([`Step::Left`]).
    left: Option<String>,
    ids: Option<(FileId, FileId)>,
}

impl Told {
    /// One step, recorded in the journal's `save` file before the request that follows it.
    fn record(
        &mut self,
        guard: &Guard<'_>,
        journal: Option<&mut Journal>,
        snap: Option<&Snapshot>,
        (target, route, sha): (&str, Route, Sha),
    ) -> Result<()> {
        // What is uploaded must be what was staged, before anything is replaced.
        if let Guard::Step(Step::Staged { uploaded, .. }) = guard {
            if uploaded.sha256 != sha {
                bail!("the upload is not the bytes staged; nothing was replaced");
            }
        }
        if let Guard::Step(Step::Left { temp }) = guard {
            self.left = Some(temp.to_string());
        }
        let j = journal.filter(|_| self.begun || snap.is_some());
        let Some(j) = j else {
            if let Guard::Step(Step::Staged { stat, .. }) = guard {
                self.staged = Some(**stat);
            }
            self.renamed |= matches!(guard, Guard::Step(Step::Renamed { .. }));
            return Ok(());
        };
        match *guard {
            Guard::Step(Step::Named { temp }) => {
                let plan = Plan::Temp {
                    route,
                    target: target.to_string(),
                    temp: temp.to_string(),
                };
                let Some(snap) = snap else { return Ok(()) };
                // Refused because another Save is recorded, it wrote nothing: that record is
                // not this Save's to clear.
                let earlier = j.pending_save().is_some();
                if let Err(e) = j.begin_save(snap, plan) {
                    self.unrecorded = !earlier;
                    return Err(e.context("the save could not be recorded; nothing was sent"));
                }
                self.begun = true;
            }
            _ if !self.begun => {}
            Guard::Step(Step::Written { stat, .. }) => j.save_created(FileStat::of(stat))?,
            Guard::Step(Step::Staged { stat, .. }) => {
                let staged = FileStat::of(stat);
                j.save_staged(staged, PostEvidence::text(&staged, sha)?)?;
                j.save_renaming()?;
                self.staged = Some(*stat);
            }
            Guard::Step(Step::Renamed { .. }) => self.renamed = true,
            Guard::Step(Step::Removed { .. }) => {}
            Guard::Step(Step::Left { .. }) => {}
            Guard::Exchanging {
                temp_id, target_id, ..
            } => {
                self.ids = Some((temp_id, target_id));
                j.save_guard(Some(Guarded::Exchanging {
                    temp: temp_id,
                    target: target_id,
                }))?;
            }
            Guard::SwappedBack { .. } => {
                if let Some((temp, target)) = self.ids {
                    j.save_guard(Some(Guarded::SwappedBack { temp, target }))?;
                }
            }
            Guard::Linked { link } => j.save_guard(Some(Guarded::Linked {
                link: link.to_string(),
            }))?,
            Guard::Committed { link } => j.save_guard(Some(Guarded::Committed {
                link: link.to_string(),
            }))?,
            Guard::Verified { link } => j.save_guard(Some(Guarded::Verified {
                link: link.to_string(),
            }))?,
            Guard::Kept { from, kept } => j.save_guard(Some(Guarded::Kept {
                from: from.to_string(),
                kept: kept.to_string(),
            }))?,
            Guard::Unguarded(_) => j.save_guard(None)?,
        }
        Ok(())
    }
}

/// One editing session's file side (§7.4, §9): where the file is, its baseline, the session's
/// backup and the journal.
pub struct Session {
    /// `[user@]host` for a remote file, `None` for a local one.
    label: Option<String>,
    /// The host in cache and backup paths.
    host: String,
    target: String,
    baseline: Baseline,
    cache: PathBuf,
    journal_fs: Arc<dyn journal::Fs>,
    backup: Option<PathBuf>,
    journal: Option<Journal>,
    /// `original`'s write on a worker, until it answers.
    keeping: Option<mpsc::Receiver<Result<OriginalRef>>>,
    /// Why nothing is kept on disk (no room for a copy of the file), once found.
    not_kept: Option<String>,
    /// The add buffer's bytes kept in chunks.
    kept_add: u64,
    /// The staged copy of a Save or Save copy on its way, until it returns: one a panic cut off
    /// is removed by [`Session::save_interrupted`] (ED-progress).
    staging: Option<PathBuf>,
    /// The file is not there yet (ED-new): the next Save creates it, never over anything
    /// ([`Session::create`]). Cleared once a Save lands, or a read again takes the file there.
    absent: bool,
    /// The session began on a file that was not there (ED-new): it is on this machine though its
    /// baseline has no device and inode until the file is made ([`Session::local`]), and there
    /// is no original to back up. Cleared once a read again takes the file there.
    new: bool,
}

impl Session {
    /// The session of a file just read (§7.4): `label` is `[user@]host` for a remote file; the
    /// journal and the backups go under `cache`.
    pub fn new(
        read: &Read,
        label: Option<&str>,
        cache: &Path,
        journal_fs: Arc<dyn journal::Fs>,
    ) -> Session {
        Session {
            label: label.map(str::to_string),
            host: crate::cache::host_key(label),
            target: read.path.clone(),
            baseline: read.baseline,
            cache: cache.to_path_buf(),
            journal_fs,
            backup: None,
            journal: None,
            keeping: None,
            not_kept: None,
            kept_add: 0,
            staging: None,
            absent: false,
            new: false,
        }
    }

    /// The session of a file on this machine that is not there yet (ED-new, 12 §11): `target`
    /// the path it is to have, its baseline [`Baseline::absent`]. Its journal is any session's,
    /// made at the first edit; its first Save creates the file (`Session::create`).
    pub fn new_file(target: &str, cache: &Path, journal_fs: Arc<dyn journal::Fs>) -> Session {
        Session {
            label: None,
            host: crate::cache::host_key(None),
            target: target.to_string(),
            baseline: Baseline::absent(),
            cache: cache.to_path_buf(),
            journal_fs,
            backup: None,
            journal: None,
            keeping: None,
            not_kept: None,
            kept_add: 0,
            staging: None,
            absent: true,
            new: true,
        }
    }

    pub fn baseline(&self) -> &Baseline {
        &self.baseline
    }

    /// The file is not there yet (ED-new): the next Save creates it.
    pub fn absent(&self) -> bool {
        self.absent
    }

    /// The file is on this machine: its baseline has a device and inode, or the session began
    /// on a new file, which has none until it is made (ED-new).
    fn local(&self) -> bool {
        self.new || self.baseline.id.is_some()
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    /// The session's backup, once its first Save made it.
    pub fn backup(&self) -> Option<&Path> {
        self.backup.as_deref()
    }

    /// The journal's folder, once there is one (`kept at <journal>`).
    pub fn journal_dir(&self) -> Option<&Path> {
        self.journal.as_ref().map(Journal::dir)
    }

    /// `host:/abs`, or the local path.
    pub fn show(&self, path: &str) -> String {
        match &self.label {
            Some(label) => format!("{label}:{path}"),
            None => path.to_string(),
        }
    }

    fn name(&self) -> String {
        remote::split_parent(&self.target).1.to_string()
    }

    /// Starts writing `original` (re-read generation `k`) on a worker — after the one still
    /// writing an earlier generation, if any, so two never write `original.tmp` at once.
    fn keep_original(&mut self, original: Original, k: u32) {
        let Some(j) = &self.journal else { return };
        let keeping = j.keeping();
        let earlier = self.keeping.take();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if let Some(earlier) = earlier {
                let _ = earlier.recv();
            }
            let _ = tx.send(keeping.write(k, original.bytes()));
        });
        self.keeping = Some(rx);
    }

    /// The journal is given up: removed, and nothing kept until the next edit (or ever, with no
    /// room).
    fn drop_journal(&mut self) {
        if let Some(j) = self.journal.take() {
            if let Err(e) = j.remove() {
                crate::debug!("journal: {e:#}");
            }
        }
        self.keeping = None;
        self.kept_add = 0;
    }

    /// Keeps the edits on disk (§9.5): called at most 250 ms after a change, at focus loss, at
    /// close, and by a Save before it starts. The first edit makes the journal and starts writing
    /// its `original`; until that is durable no generation is published (`keeping…`). Then the
    /// add buffer's new bytes become one `add-<n>` and the pieces one generation. The status.
    pub fn keep(&mut self, editor: &Editor) -> Keep {
        let b = editor.buffer();
        if let Some(why) = &self.not_kept {
            return match b.is_saved() && self.journal.is_none() {
                true => Keep::Clean,
                false => Keep::NotKept(why.clone()),
            };
        }
        if self.journal.is_none() {
            if b.is_saved() {
                return Keep::Clean;
            }
            match Journal::create(
                self.journal_fs.clone(),
                &self.cache,
                &self.host,
                &self.target,
                Kind::Text,
            ) {
                Ok(j) => self.journal = Some(j),
                Err(e) => return Keep::NotKept(format!("{e:#}")),
            }
            self.keep_original(b.original().clone(), b.generation());
        }
        if let Some(status) = self.original_answer(false) {
            return status;
        }
        match self.publish(editor) {
            Ok(Some(_)) if b.is_saved() => Keep::Clean,
            Ok(Some(_)) => Keep::Kept,
            Ok(None) => Keep::Keeping,
            Err(e) => Keep::NotKept(format!("{e:#}")),
        }
    }

    /// The answer of the worker writing `original` — waited for with `block` — taken: the original
    /// kept, or the journal given up (no room). `Some(status)` where [`Session::keep`] stops.
    fn original_answer(&mut self, block: bool) -> Option<Keep> {
        let rx = self.keeping.as_ref()?;
        let lost = || Err(anyhow!("the copy of the file was not written"));
        let answer = match block {
            true => rx.recv().unwrap_or_else(|_| lost()),
            false => match rx.try_recv() {
                Ok(answer) => answer,
                Err(mpsc::TryRecvError::Empty) => return Some(Keep::Keeping),
                Err(mpsc::TryRecvError::Disconnected) => lost(),
            },
        };
        self.keeping = None;
        let kept = answer.and_then(|kept| match &mut self.journal {
            Some(j) => j.original_kept(kept),
            None => Ok(()),
        });
        let e = kept.err()?;
        let why = match journal::is_no_room(&e) {
            true => journal::NoRoom.to_string(),
            false => format!("{e:#}"),
        };
        self.drop_journal();
        self.not_kept = Some(why.clone());
        Some(Keep::NotKept(why))
    }

    /// The add buffer's new bytes kept, then the generation ([`Session::snapshot`]); `None`
    /// while the original the pieces were made on is not durable yet.
    fn publish(&mut self, editor: &Editor) -> Result<Option<journal::GenRef>> {
        let b = editor.buffer();
        let Some(j) = &mut self.journal else {
            return Ok(None);
        };
        if j.original().is_none_or(|o| o.k != b.generation()) {
            return Ok(None);
        }
        if b.add_len() > self.kept_add {
            let parts: Vec<&[u8]> = b.add_chunks(self.kept_add..b.add_len()).collect();
            j.keep_add(&parts)?;
            self.kept_add = b.add_len();
        }
        let Some(snap) = self.snapshot(editor, &self.baseline) else {
            return Ok(None);
        };
        let Some(j) = &mut self.journal else {
            return Ok(None);
        };
        j.publish(&snap).map(Some)
    }

    /// [`snapshot`] of this session's journal.
    fn snapshot(&self, editor: &Editor, baseline: &Baseline) -> Option<Snapshot> {
        snapshot(editor, self.journal.as_ref()?, self.kept_add, baseline)
    }

    /// The session's first Save backs up the original as opened (§9.1 step 3): a hard link of the
    /// journal's `original` where it holds these bytes and `<cache>` is one volume, else a copy,
    /// at `<cache>/.backup/<host>/<abs>.<stamp>` (`-<random>` when taken). Printed.
    fn ensure_backup(&mut self, editor: &Editor) -> Result<PathBuf> {
        if let Some(path) = &self.backup {
            return Ok(path.clone());
        }
        let b = editor.buffer();
        let linked = self.journal.as_ref().and_then(|j| {
            j.original()
                .filter(|o| o.k == b.generation())
                .map(|_| j.dir().join("original"))
        });
        let path = self.new_backup(|path| match &linked {
            Some(from) => match std::fs::hard_link(from, path) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                    crate::debug!("backup by link: {e}; copying");
                    write_new(path, b.original().bytes())
                }
                done => done,
            },
            None => write_new(path, b.original().bytes()),
        })?;
        // On the standard error: under `sopen --tui` the standard output is the screen, and
        // what goes to the standard error is kept and printed once the terminal is let go.
        eprintln!(
            "backup of {} at {}",
            self.show(&self.target),
            path.display()
        );
        self.backup = Some(path.clone());
        Ok(path)
    }

    /// A new file in the backup folder, made by `make` at the first free name.
    fn new_backup(&self, mut make: impl FnMut(&Path) -> std::io::Result<()>) -> Result<PathBuf> {
        let first =
            crate::cache::backup_path(&self.cache, &self.host, &self.target, SystemTime::now());
        if let Some(dir) = first.parent() {
            crate::cache::private_dir(dir)?;
        }
        for attempt in 0..32 {
            let path = match attempt {
                0 => first.clone(),
                _ => {
                    let mut name = first.file_name().unwrap_or_default().to_os_string();
                    name.push(format!("-{}", &remote::random_hex()[..8]));
                    first.with_file_name(name)
                }
            };
            match make(&path) {
                Ok(()) => {
                    // The backup's name made durable in its folder.
                    let dir = path.parent().unwrap_or(Path::new("/"));
                    std::fs::File::open(dir)
                        .and_then(|d| d.sync_all())
                        .with_context(|| format!("cannot make {} durable", dir.display()))?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(e)
                        .with_context(|| format!("cannot write the backup {}", path.display()))
                }
            }
        }
        bail!("no free name for a backup beside {}", first.display())
    }

    /// The pieces in order, into a new owner-only file under `.edits` (§9.1 step 4), hashed on
    /// the way and fsynced.
    fn stage(&self, editor: &Editor) -> Result<(PathBuf, remote::Uploaded)> {
        let edits = crate::cache::edits_path(&self.cache, &self.host, &self.target);
        let (path, file) = crate::gui::create_keep(&edits, "edited")?;
        let written = (|| -> Result<remote::Uploaded> {
            let mut out = Hashing::new(BufWriter::with_capacity(1 << 20, &file));
            editor.buffer().write_to(&mut out)?;
            out.flush()?;
            let up = out.finish();
            file.sync_all()?;
            Ok(up)
        })();
        match written {
            Ok(up) => Ok((path, up)),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e.context(format!("cannot write {}", path.display())))
            }
        }
    }

    /// Save (§9.1): see [`Session::save_with`].
    pub fn save(&mut self, editor: &mut Editor, fs: &mut dyn RemoteFs) -> Result<Saved> {
        self.save_with(editor, fs, &mut |_, _| Ok(()), &NEVER)
    }

    /// Save by §9.1's steps: refused where the server cannot replace a file in one step; a cut-off
    /// Save of this session reconciled first, never repeated blindly; the session's first Save
    /// backs the original up; the pieces staged; [`RemoteFs::replace_guarded`], each step
    /// recorded first. `observe` hears every step after it was recorded, with the record (the
    /// tests' hooks); an error from it stops the Save there, as a failure would. `stop` (Esc,
    /// ED-progress) is looked at before the backup and the staging, and a Save that fails with it
    /// set removes its staged copy: the edits are in the editor and the journal. A file not there
    /// yet is created instead (`Session::create`, ED-new); a new file's later Saves back nothing
    /// up — what they replace is this session's own.
    pub fn save_with(
        &mut self,
        editor: &mut Editor,
        fs: &mut dyn RemoteFs,
        observe: &mut dyn FnMut(&Guard<'_>, Option<&journal::SaveIntent>) -> Result<()>,
        stop: &AtomicBool,
    ) -> Result<Saved> {
        if !fs.can_replace() {
            let line = format!(
                "{} was not touched: {CANNOT_REPLACE}",
                self.show(&self.target)
            );
            return Ok(Saved::CannotReplace(line));
        }
        if let Some(found) = self.settle(editor, fs)? {
            return Ok(found);
        }
        if stop.load(Ordering::Relaxed) {
            bail!(remote::Cancelled);
        }
        if self.absent {
            let saved = self.create(editor, fs, observe, stop);
            self.staging = None;
            return saved;
        }
        let backup = match self.new {
            true => None,
            false => {
                let made = self.backup.is_none();
                let backup = self.ensure_backup(editor)?;
                made.then_some(backup)
            }
        };
        let base = self.baseline;
        let saved = self.replace(editor, fs, observe, (backup, base), stop);
        self.staging = None;
        saved
    }

    /// The first Save of a file that is not there yet (ED-new, 12 §11): the document staged
    /// (§9.1 step 4) and kept first, as any Save's; then written into a temp beside the file,
    /// created exclusively — 0666 minus the umask, as `cp` makes a new file — and moved to the
    /// file's name by a move that never replaces anything ([`RemoteFs::move_new`]); Esc is looked
    /// at up to that move. No backup: there is no original. A name taken since the editor opened
    /// is E22's conflict — the temp removed, nothing written over that file, the staged copy kept.
    /// Landed, the file made is the baseline and the session that of any file.
    fn create(
        &mut self,
        editor: &mut Editor,
        fs: &mut dyn RemoteFs,
        observe: &mut dyn FnMut(&Guard<'_>, Option<&journal::SaveIntent>) -> Result<()>,
        stop: &AtomicBool,
    ) -> Result<Saved> {
        let (staged, up) = self.stage(editor)?;
        self.staging = Some(staged.clone());
        // The edits as they are, kept first, as before any Save (07 §3).
        let _ = self.keep(editor);
        if self.keeping.is_some() {
            let _ = self.original_answer(true);
            let _ = self.keep(editor);
        }
        let target = self.target.clone();
        let (dir, name) = remote::split_parent(&target);
        let temp = remote::join(dir, &format!(".{name}.sopen-{}", remote::random_hex()));
        let mut tracked = Tracked::new(fs);
        let made = made_new(&mut tracked, &staged, (&temp, &target), &up, observe, stop);
        let left = std::mem::take(&mut tracked.left);
        drop(tracked);
        let (stat, id) = match made {
            Ok(Made::Moved(stat, id)) => (stat, id),
            Ok(Made::Taken(now)) => {
                let line = format!(
                    "{name} appeared on disk since the editor opened: nothing was written over it"
                );
                let notes = left
                    .iter()
                    .map(|path| format!("{} could not be removed", self.show(path)))
                    .collect();
                return self.conflict_kept(staged, now, line, notes);
            }
            Err(e) if stop.load(Ordering::Relaxed) && !remote::is_outcome_unknown(&e) => {
                return Err(failed(&e, drop_staged(&staged), left));
            }
            Err(e) => return Err(failed(&e, Some(&staged), left)),
        };
        // The new name made durable in its folder; the file is there whatever this says.
        let mut notes = Vec::new();
        if let Err(e) = fs.sync_dir(dir) {
            notes.push(format!("{e:#}"));
        }
        self.baseline = Baseline::of(&stat, up.sha256, id);
        self.absent = false;
        editor.mark_saved();
        self.landed(editor, &Told::default());
        let _ = std::fs::remove_file(&staged);
        Ok(Saved::Written {
            file: self.show(&target),
            bytes: up.size,
            encoding: editor.buffer().encoding(),
            backup: None,
            kept: None,
            unguarded: None,
            notes,
        })
    }

    /// A Save of this session cut off with an unknown outcome (07 §3.1): reconciled from fresh
    /// reads before anything is written again. Landed: nothing is written again. Not landed: the
    /// record goes and this Save goes on. Unknown: refused, saying what to check.
    fn settle(&mut self, editor: &mut Editor, fs: &mut dyn RemoteFs) -> Result<Option<Saved>> {
        let Some(intent) = self
            .journal
            .as_ref()
            .and_then(|j| j.pending_save())
            .cloned()
        else {
            return Ok(None);
        };
        let r = journal::reconcile(&intent, &self.host, &mut Look(fs, None));
        let show = |p: &str| self.show(p);
        let mut notes = act(fs, &r, &intent.target, &show);
        let line = r.line.replace("(found on reopen)", "(found now)");
        let j = self.journal.as_mut().context("the journal is gone")?;
        match r.outcome {
            journal::Outcome::Landed => {
                j.clear_save()?;
                if let (Some((base, _)), Some(now)) = (r.next, fs.lstat_opt(&intent.target)?) {
                    let id = fs.file_id(&intent.target)?.map(|(id, _)| id);
                    let sha = base.sha256.context("a text save's baseline has its hash")?;
                    self.baseline = Baseline::of(&now, sha, id.filter(|_| self.local()));
                    self.absent = false;
                    if document_sha(editor) == sha {
                        editor.mark_saved();
                    }
                }
                notes.insert(0, format!("{line}: nothing was written again"));
                Ok(Some(Saved::Found { notes }))
            }
            journal::Outcome::NotLanded => {
                j.clear_save()?;
                Ok(None)
            }
            journal::Outcome::InPart | journal::Outcome::Unknown => {
                bail!("{line}; nothing was written this time")
            }
        }
    }

    /// §9.1 steps 4–6: stage, the guarded replace recorded in the journal, and what landed —
    /// against `base`, which becomes the session's baseline only once the replace has landed
    /// (Overwrite's read of the file as it is now, E23, moves nothing until then).
    fn replace(
        &mut self,
        editor: &mut Editor,
        fs: &mut dyn RemoteFs,
        observe: &mut dyn FnMut(&Guard<'_>, Option<&journal::SaveIntent>) -> Result<()>,
        (backup, base): (Option<PathBuf>, Baseline),
        stop: &AtomicBool,
    ) -> Result<Saved> {
        if stop.load(Ordering::Relaxed) {
            bail!(remote::Cancelled);
        }
        let (staged, up) = self.stage(editor)?;
        self.staging = Some(staged.clone());
        // The generation before the Save (07 §3): the edits as they are, kept first — once the
        // original they are made on is durable, waited for, so every phase is recorded (E32).
        let _ = self.keep(editor);
        if self.keeping.is_some() {
            let _ = self.original_answer(true);
            let _ = self.keep(editor);
        }
        let snap = self.snapshot(editor, &base);
        let route = match (base.id, fs.can_link()) {
            (Some(_), _) => Route::Exchange,
            (None, true) => Route::Link,
            (None, false) => Route::Upload,
        };
        let target = self.target.clone();
        let mut told = Told::default();
        let journal = &mut self.journal;
        let mut tracked = Tracked::new(fs);
        let result = tracked.replace_guarded(
            &staged,
            &target,
            base.fingerprint(),
            base.id,
            &mut |guard| {
                told.record(
                    &guard,
                    journal.as_mut(),
                    snap.as_ref(),
                    (&target, route, up.sha256),
                )?;
                observe(&guard, journal.as_ref().and_then(|j| j.pending_save()))
            },
        );
        let left = std::mem::take(&mut tracked.left);
        drop(tracked);
        let landed = match result {
            Ok(Replaced {
                outcome: WriteOutcome::Written { now, notes },
                kept,
                unguarded,
            }) => (now, notes, kept, unguarded),
            // Landed, but what followed the rename failed: the staged temp is what the file became.
            Err(e) if told.renamed && told.staged.is_some() => {
                let stat = told.staged.unwrap_or_else(|| unreachable!("checked above"));
                (stat, vec![format!("{e:#}")], None, None)
            }
            Ok(Replaced {
                outcome: WriteOutcome::Conflict { now, reason, notes },
                ..
            }) => {
                self.not_landed(&told, false);
                return self.conflict(staged, now, reason, notes);
            }
            Err(e) => {
                // Once the exchange is recorded, which file is where is the record's to tell:
                // it stays for the next Save to reconcile (by device and inode).
                let unknown = remote::is_outcome_unknown(&e)
                    || told.left.is_some()
                    || !left.is_empty()
                    || told.ids.is_some();
                self.not_landed(&told, unknown);
                let mut left = left;
                if let Some(temp) = told.left.clone().filter(|t| !left.contains(t)) {
                    left.push(temp);
                }
                // Stopped (Esc): the staged copy goes — the edits are in the editor and the
                // journal — unless a request went unanswered, whose line names it.
                if stop.load(Ordering::Relaxed) && !remote::is_outcome_unknown(&e) {
                    return Err(failed(&e, drop_staged(&staged), left));
                }
                return Err(failed(&e, Some(&staged), left));
            }
        };
        let (now, mut notes, kept, unguarded) = landed;
        let id = match base.id {
            Some(_) => fs.file_id(&target).ok().flatten().map(|(id, _)| id),
            None => None,
        };
        self.baseline = Baseline::of(&now, up.sha256, id);
        self.absent = false;
        editor.mark_saved();
        // The link check never finished (still `committed`), or the version it found was not
        // moved (still `kept` at the link): the record stays, and the next Save runs it first.
        let unfinished = self
            .journal
            .as_ref()
            .and_then(|j| j.pending_save())
            .and_then(|i| i.guard.as_ref())
            .is_some_and(|g| match g {
                Guarded::Committed { .. } => true,
                Guarded::Kept { from, .. } => kept.as_deref() == Some(from.as_str()),
                _ => false,
            });
        match (unfinished && told.begun, self.journal.as_mut()) {
            (true, Some(j)) => j.save_unknown(),
            _ => self.landed(editor, &told),
        }
        if let Some(u) = unguarded {
            let key = match (u, self.baseline.id) {
                (Unguarded::NoExchange, Some(id)) => format!("dev {}", id.dev),
                _ => format!("host {}", self.host),
            };
            if first_time(key) {
                notes.insert(0, u.line().to_string());
            }
        }
        let _ = std::fs::remove_file(&staged);
        Ok(Saved::Written {
            file: self.show(&target),
            bytes: up.size,
            encoding: editor.buffer().encoding(),
            backup,
            kept,
            unguarded,
            notes,
        })
    }

    /// A Save landed: its record ends, and the journal stays with one generation of the saved
    /// document against the new baseline (§9.5: undo past a Save stays kept).
    fn landed(&mut self, editor: &Editor, told: &Told) {
        let Some(j) = self.journal.take() else { return };
        if !told.begun {
            self.journal = Some(j);
            let _ = self.keep(editor);
            return;
        }
        let snap = snapshot(editor, &j, self.kept_add, &self.baseline);
        match j.save_landed(snap.as_ref()) {
            Ok(j) => self.journal = j,
            Err(e) => {
                eprintln!("sopen: {e:#}");
                self.kept_add = 0;
            }
        }
        if self.journal.is_none() {
            self.kept_add = 0;
        }
    }

    /// A Save that did not land: its record goes and the edits stay — or, with an unknown
    /// outcome, the record stays for the next Save to reconcile.
    fn not_landed(&mut self, told: &Told, unknown: bool) {
        let Some(j) = self.journal.as_mut() else {
            return;
        };
        let ended = if told.unrecorded {
            j.clear_save()
        } else if !told.begun {
            Ok(())
        } else if unknown {
            j.save_unknown();
            Ok(())
        } else {
            j.save_not_landed()
        };
        if let Err(e) = ended {
            eprintln!("sopen: {e:#}");
        }
    }

    /// §9.2: nothing was written over the file; the staged copy is kept under `.edits`.
    fn conflict(
        &mut self,
        staged: PathBuf,
        now: Option<Stat>,
        reason: String,
        notes: Vec<String>,
    ) -> Result<Saved> {
        let line = format!("{} changed since it was read ({reason})", self.name());
        self.conflict_kept(staged, now, line, notes)
    }

    /// E22's conflict said by `line` (`now`: the file as it is): the staged copy kept under
    /// `.edits`, Overwrite offered where the file is a regular file.
    fn conflict_kept(
        &mut self,
        staged: PathBuf,
        now: Option<Stat>,
        line: String,
        notes: Vec<String>,
    ) -> Result<Saved> {
        let edits = crate::cache::edits_path(&self.cache, &self.host, &self.target);
        let (kept, _) = crate::gui::create_keep(&edits, "conflict")?;
        if let Err(e) = std::fs::rename(&staged, &kept) {
            let _ = std::fs::remove_file(&kept);
            return Err(e)
                .with_context(|| format!("cannot keep the edited copy at {}", kept.display()));
        }
        let overwrite = now.is_some_and(|s| s.is_file && !s.is_symlink);
        Ok(Saved::Conflict {
            line,
            overwrite,
            staged: kept,
            notes,
        })
    }

    /// Overwrite (§9.2, E23): see [`Session::overwrite_with`].
    pub fn overwrite(&mut self, editor: &mut Editor, fs: &mut dyn RemoteFs) -> Result<Saved> {
        self.overwrite_with(editor, fs, &mut |_, _| Ok(()), &NEVER)
    }

    /// Overwrite, a second guarded replace and never a way around the checks: the file is read
    /// again as it is now into the backup folder (its path printed), that read — its stat,
    /// SHA-256 and device and inode — becomes the baseline, and the Save's steps 4–6 run against
    /// it, so a change after that read is caught again. Refused for a file that is gone, a link
    /// or not a regular file: there is no version to back up. That read becomes the session's
    /// baseline only once the replace has landed: an Overwrite stopped (`stop`, Esc) or failed
    /// leaves the baseline as it was, so the next Save asks again.
    pub fn overwrite_with(
        &mut self,
        editor: &mut Editor,
        fs: &mut dyn RemoteFs,
        observe: &mut dyn FnMut(&Guard<'_>, Option<&journal::SaveIntent>) -> Result<()>,
        stop: &AtomicBool,
    ) -> Result<Saved> {
        if !fs.can_replace() {
            let line = format!(
                "{} was not touched: {CANNOT_REPLACE}",
                self.show(&self.target)
            );
            return Ok(Saved::CannotReplace(line));
        }
        if let Some(found) = self.settle(editor, fs)? {
            return Ok(found);
        }
        if stop.load(Ordering::Relaxed) {
            bail!(remote::Cancelled);
        }
        let target = self.target.clone();
        match fs.lstat_opt(&target)? {
            Some(s) if s.is_file && !s.is_symlink => {}
            _ => bail!(
                "{} is gone, a link or not a regular file: there is no version to back up, so \
                 there is no Overwrite — Save As… or Save copy keeps your text",
                self.name()
            ),
        }
        let local = self.local();
        let id = |fs: &mut dyn RemoteFs| -> Result<Option<FileId>> {
            Ok(match local {
                true => fs.file_id(&target)?.map(|(id, _)| id),
                false => None,
            })
        };
        let before = id(fs)?;
        let mut at = None;
        let backup = self.new_backup(|path| {
            if std::fs::symlink_metadata(path).is_ok() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            let fetched = fs
                .fetch(&target, path, &mut |_, _| {})
                .map_err(|e| std::io::Error::other(format!("{e:#}")))?;
            at = Some(fetched);
            Ok(())
        })?;
        let at = at.context("the file was not read")?;
        if id(fs)? != before {
            bail!("{} kept changing while it was read; try again", self.name());
        }
        eprintln!("backup of {} at {}", self.show(&target), backup.display());
        let sha = at.sha256.context("a fetch hashes what it read")?;
        let base = Baseline::of(&at, sha, before);
        let saved = self.replace(editor, fs, observe, (Some(backup), base), stop);
        self.staging = None;
        saved
    }

    /// Save copy (07 §6): `<stem>.edited<ext>` beside the file (`-N` when taken), never over
    /// anything. The printed path of the new file. One that fails names what of it is left
    /// beside the file; stopped (`stop`, Esc) its staged copy goes too.
    pub fn save_copy(
        &mut self,
        editor: &Editor,
        fs: &mut dyn RemoteFs,
        stop: &AtomicBool,
    ) -> Result<String> {
        let (staged, _) = self.stage(editor)?;
        self.staging = Some(staged.clone());
        let (dir, name) = remote::split_parent(&self.target);
        let wanted = crate::gui::edited_name(name);
        let mut tracked = Tracked::new(fs);
        let published = tracked.write_new_sibling(&staged, dir, &wanted);
        let left = std::mem::take(&mut tracked.left);
        self.staging = None;
        match published {
            Ok(made) => {
                let _ = std::fs::remove_file(&staged);
                Ok(self.show(&remote::join(dir, &made)))
            }
            Err(e) if stop.load(Ordering::Relaxed) && !remote::is_outcome_unknown(&e) => {
                Err(failed(&e, drop_staged(&staged), left))
            }
            Err(e) => Err(failed(&e, Some(&staged), left)),
        }
    }

    /// Save As… (07 §7): the document to a local path, never over anything (`binary::save_new`:
    /// a name taken is [`SaveError::Exists`], untouched).
    pub fn save_as(&self, editor: &Editor, dest: &Path) -> std::result::Result<SavedTo, SaveError> {
        crate::gui::binary::save_new(dest, |file| {
            let mut out = BufWriter::with_capacity(1 << 20, file);
            let n = editor.buffer().write_to(&mut out)?;
            out.flush()?;
            Ok(n)
        })
    }

    /// Reload (§9.2): the edits discarded and the file as it is now taken (`read`, at the
    /// caret's line — the screen's); the journal goes.
    pub fn reload(&mut self, editor: &mut Editor, read: Read, doubt: Doubt) {
        self.drop_journal();
        self.not_kept = None;
        self.target = read.path;
        self.baseline = read.baseline;
        (self.absent, self.new) = (false, false);
        editor.reread(read.original, doubt);
    }

    /// E30's re-read of a clean editor (§9.4): the file as it is now is the new original,
    /// generation `k` + 1 (§9.5). The journal, if any, writes it as its `original` before any
    /// generation names it. A new file's session (ED-new) is that file's from then on.
    pub fn reread(&mut self, editor: &mut Editor, read: Read, doubt: Doubt) {
        self.target = read.path;
        self.baseline = read.baseline;
        (self.absent, self.new) = (false, false);
        editor.reread(read.original.clone(), doubt);
        self.keep_original(read.original, editor.buffer().generation());
    }

    /// The editor closes: with nothing unsaved the journal goes (§9.5); else it stays for the
    /// next F4's Restore.
    pub fn close(mut self, editor: &Editor) {
        if editor.buffer().is_saved() {
            self.drop_journal();
        }
    }

    /// Discard (§9.6): the journal goes.
    pub fn discard(mut self) {
        self.drop_journal();
    }

    /// A Save or Save copy of this session that panicked mid-way (ED-progress): what it
    /// recorded stays, as a Save with no reply does — an unknown outcome, which the next Save
    /// reconciles first; its staged copy goes (the edits are in the editor and the journal).
    pub fn save_interrupted(&mut self) {
        if let Some(j) = self.journal.as_mut() {
            j.save_unknown();
        }
        if let Some(staged) = self.staging.take() {
            let _ = drop_staged(&staged);
        }
    }
}

/// The document as a text generation of `j` against `baseline`: the original it is made on, the
/// chunks, the pieces. `None` until the original and every byte of the add buffer (`kept_add`
/// of it kept) are durable.
fn snapshot(editor: &Editor, j: &Journal, kept_add: u64, baseline: &Baseline) -> Option<Snapshot> {
    let b = editor.buffer();
    let original = j.original().filter(|o| o.k == b.generation())?;
    if kept_add != b.add_len() {
        return None;
    }
    let pieces = b
        .pieces()
        .iter()
        .map(|p| match b.span(p) {
            Span::Original { range, .. } => TextPiece::Original(range),
            Span::Add(range) => TextPiece::Add(range),
        })
        .collect();
    let edits = TextEdits {
        encoding: b.encoding().label().to_string(),
        id: baseline.id,
        original,
        chunks: j.chunks().to_vec(),
        add: b.add_len(),
        saved: b.is_saved(),
        pieces,
    };
    Some(Snapshot {
        baseline: baseline.fingerprint(),
        seen: Seen::whole(baseline.sha256),
        edits: edits.to_text(),
        pastes: Vec::new(),
    })
}

/// The SHA-256 of the document as a Save would stage it.
fn document_sha(editor: &Editor) -> Sha {
    let mut out = Hashing::new(std::io::sink());
    let _ = editor.buffer().write_to(&mut out);
    out.finish().sha256
}

/// A new owner-only file at `path`, holding `bytes`; `AlreadyExists` when anything is there.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

/// A journal an earlier session left (§9.5): the recovery row's Restore · Later · Discard, with
/// the journal's size beside its date. Later is dropping it: it stays, and is offered again at
/// the file's next F4.
pub struct Recovery {
    pub orphan: Orphan,
    pub size: u64,
    pub date: Option<SystemTime>,
}

impl Recovery {
    /// Its generation is the file as last saved: nothing unsaved to offer.
    pub fn saved(&self) -> bool {
        match &self.orphan.found {
            journal::Found::Edits(gen) => TextEdits::parse(&gen.edits).is_ok_and(|e| e.saved),
            journal::Found::Unusable { .. } => false,
        }
    }
}

/// The text journals of `target` on `host` that sessions now gone left, newest first.
pub fn recoveries(
    journal_fs: &Arc<dyn journal::Fs>,
    cache: &Path,
    host: &str,
    target: &str,
) -> Result<Vec<Recovery>> {
    let orphans = journal::orphans(journal_fs, cache, host, target)?;
    Ok(orphans
        .into_iter()
        .filter(|o| match &o.found {
            journal::Found::Edits(gen) => gen.head.kind == Kind::Text,
            journal::Found::Unusable { generation, .. } => generation
                .as_ref()
                .is_none_or(|g| g.head.kind == Kind::Text),
        })
        .map(|orphan| {
            let date = match &orphan.found {
                journal::Found::Edits(gen) => Some(gen.head.created),
                journal::Found::Unusable { generation, .. } => {
                    generation.as_ref().map(|g| g.head.created)
                }
            };
            Recovery {
                size: orphan.size(),
                date,
                orphan,
            }
        })
        .collect())
}

/// What Restore rebuilt (§9.5): the editor and its session, and the lines to show.
pub struct Restored {
    pub editor: Editor,
    pub session: Session,
    pub lines: Vec<String>,
}

/// What Restore came to.
pub enum Restoring {
    Restored(Box<Restored>),
    /// The cut-off Save the journal recorded had landed and nothing later was kept: nothing to
    /// restore, and the journal is gone.
    Landed(Vec<String>),
    /// Refused before anything was changed (`why`): the journal is as it was, and its
    /// [`Recovery`] — its lock never let go — is handed back, to be offered again, refused.
    Refused {
        rec: Box<Recovery>,
        why: String,
    },
    /// Esc ([`Stop`]) before anything was changed: handed back as a refusal is, the journal as
    /// it was and its lock held — to be offered again.
    Stopped(Box<Recovery>),
}

/// What Discard came to.
pub enum Discarding {
    /// The journal removed — a cut-off Save it recorded settled first — and what the owner must
    /// hear.
    Done(Vec<String>),
    /// Esc ([`Stop`]) before anything was changed: the journal as it was, its lock held.
    Stopped(Box<Recovery>),
}

/// Esc for a Restore or Discard (ED-progress): `stop` is looked at between the chunks of every
/// read made before anything changes — the cut-off Save's reconcile, Restore's hash of the file
/// — and a read it cuts short stops the Restore or Discard there, its [`Recovery`] handed back.
/// `settle` is asked once, right before the first change (the settle of a cut-off Save, or
/// Restore taking the journal over): `false`, the stop came first and nothing changes; from
/// `true` on it runs to its end, its reads not cut short.
pub struct Stop<'a> {
    pub stop: &'a AtomicBool,
    pub settle: &'a dyn Fn() -> bool,
}

static NEVER: AtomicBool = AtomicBool::new(false);

fn goes() -> bool {
    true
}

impl Stop<'static> {
    /// No Esc: the Restore or Discard always runs to its end.
    pub fn never() -> Self {
        Stop {
            stop: &NEVER,
            settle: &goes,
        }
    }
}

impl Stop<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The first change is next: whether it goes (no stop came before it).
    fn settles(&self) -> bool {
        !self.stopped() && (self.settle)()
    }
}

/// What Restore checked before changing anything: the generation, the buffer rebuilt from the
/// journal alone, and what the session is made of.
struct Checked {
    gen: journal::Generation,
    name: String,
    edits: TextEdits,
    base: Fingerprint,
    sha: Sha,
    buffer: Buffer<super::ops::Sel>,
    doubt: Doubt,
}

/// Every check Restore makes that can refuse, reading only: the generation whole and the
/// editor's, the original and the chunks the ones it names, the pieces fitting them.
fn check_restore(orphan: &Orphan, guessed: bool) -> Result<Checked> {
    let journal::Found::Edits(gen) = &orphan.found else {
        bail!("these edits cannot be restored: Later or Discard");
    };
    let gen = gen.clone();
    let name = remote::split_parent(&gen.head.path).1.to_string();
    if gen.head.kind != Kind::Text {
        bail!(
            "{name}'s journal is the {} window's, not the editor's",
            gen.head.kind.word()
        );
    }
    let backing = orphan.text()?;
    let edits = backing.edits;
    let encoding = Encoding::from_label(&edits.encoding)
        .with_context(|| format!("the journal names an unknown encoding {}", edits.encoding))?;
    let base = gen.head.baseline;
    let sha = base
        .sha256
        .context("a text journal's baseline has its hash")?;
    let k = edits.original.k;
    let spans: Vec<Span> = edits
        .pieces
        .iter()
        .map(|p| match p {
            TextPiece::Original(range) => Span::Original {
                k,
                range: range.clone(),
            },
            TextPiece::Add(range) => Span::Add(range.clone()),
        })
        .collect();
    let original = Original::new(backing.original, encoding);
    let doubt = Doubt::of(&original, guessed);
    let buffer = Buffer::restore(original, k, backing.add, &spans)
        .map_err(|_| anyhow!("the journal's pieces do not fit its original and add buffer"))?;
    Ok(Checked {
        gen,
        name,
        edits,
        base,
        sha,
        buffer,
        doubt,
    })
}

/// Restore (§9.5, ES-3): every check that can refuse runs first and changes nothing — the
/// generation whole and the editor's, the original and the chunks the ones it names, the pieces
/// fitting them — so a journal refused is left exactly as it was, a Save it records as cut off
/// not yet settled, and its [`Recovery`] is handed back ([`Restoring::Refused`]) with its lock
/// still held (ED-recover). Then that Save is reconciled (its temp and its other file acted on)
/// and its record ended whatever the outcome but landed (07 §3.1: the line names what to check;
/// a record that cannot be read is an unknown outcome), and the session takes the journal over.
/// A failure from then on says what the reconcile settled with why. The file as it is now only
/// decides whether the edits are against it (else the line says so, and Save asks).
///
/// `esc` (ED-progress): every read before the first change — the reconcile's, and the hash of
/// the file when no Save was cut off — stops at its next chunk once Esc came, and the Recovery is
/// handed back as a refusal hands it ([`Restoring::Stopped`]). From the settle on (`esc.settle`
/// said yes) it runs to its end.
pub fn restore(
    rec: Recovery,
    fs: &mut dyn RemoteFs,
    label: Option<&str>,
    cache: &Path,
    journal_fs: Arc<dyn journal::Fs>,
    guessed: bool,
    esc: &Stop<'_>,
) -> Result<Restoring> {
    let Checked {
        gen,
        name,
        edits,
        base,
        sha,
        buffer,
        doubt,
    } = match check_restore(&rec.orphan, guessed) {
        Ok(checked) => checked,
        Err(why) => {
            let why = format!("{why:#}");
            let rec = Box::new(rec);
            return Ok(Restoring::Refused { rec, why });
        }
    };
    // The cut-off Save's reconcile reads only; Esc during it, or before the settle, changes
    // nothing — the Recovery is handed back.
    let reconciled = rec.orphan.reconcile(&mut Look(fs, Some(esc.stop)));
    let cut_off = reconciled.is_some();
    if (cut_off || esc.stopped()) && !esc.settles() {
        return Ok(Restoring::Stopped(Box::new(rec)));
    }
    let Recovery {
        mut orphan,
        size,
        date,
    } = rec;
    // Nothing refused: the cut-off Save is settled, then the journal taken over.
    let show = |p: &str| match label {
        Some(label) => format!("{label}:{p}"),
        None => p.to_string(),
    };
    let mut lines = Vec::new();
    // What failed once the settle began, with what it settled (a kept temp's name among them).
    let with = |lines: &[String], e: anyhow::Error| match lines.is_empty() {
        true => e,
        false => anyhow!("{}; {e:#}", lines.join("; ")),
    };
    // A cut-off Save found landed with edits kept after it: the file is that Save's, and its
    // baseline the one the edits are now against (as the next Save's `settle` takes it).
    let mut landed = None;
    if let Some(r) = reconciled {
        let target = match &orphan.save {
            journal::SaveFile::Intent(intent) => intent.target.clone(),
            _ => String::new(),
        };
        let notes = act(fs, &r, &target, &show);
        lines.push(r.line.clone());
        lines.extend(notes);
        match r.outcome {
            journal::Outcome::Landed => match orphan.landed().map_err(|e| with(&lines, e))? {
                Some(later) => {
                    orphan = later;
                    let sha = r.next.as_ref().and_then(|(base, _)| base.sha256);
                    let now = fs.lstat_opt(&target).map_err(|e| with(&lines, e))?;
                    if let (Some(now), Some(sha)) = (now, sha) {
                        let id = fs.file_id(&target).map_err(|e| with(&lines, e))?;
                        landed = Some((now, sha, id.map(|(id, _)| id)));
                    }
                }
                None => return Ok(Restoring::Landed(lines)),
            },
            // 07 §3.1: Restore of a journal whose Save did not land, or whose outcome is
            // unknown or in part, takes the edits over and ends the record — the line above
            // has named what to check, and the edits are the session's from then on.
            journal::Outcome::NotLanded | journal::Outcome::InPart | journal::Outcome::Unknown => {
                orphan.clear_save().map_err(|e| with(&lines, e))?
            }
        }
    }
    let check = match landed {
        // The file is the landed Save's: the edits are against it.
        Some(_) => journal::Restore::Apply { notes: Vec::new() },
        // Once a cut-off Save was settled the hash runs to its end; before, Esc cuts it short.
        None => {
            let stop = (!cut_off).then_some(esc.stop);
            journal::restore_check(&gen, Kind::Text, &mut Look(fs, stop))
        }
    };
    // A new file's journal (ED-new): a session here whose baseline has no device and inode — a
    // file read here always has them — and is [`Baseline::absent`]. Its Session is a new file's
    // again: its first Save creates the file, and one there by then is E22's conflict.
    let base_was = Baseline {
        size: base.size,
        mtime: base.mtime,
        sha256: sha,
        id: edits.id,
    };
    let new = label.is_none() && base_was == Baseline::absent();
    let absent = new && landed.is_none();
    let still_absent = absent && matches!(fs.lstat_opt(&gen.head.path), Ok(None));
    // Nothing changed yet (no Save was cut off): Esc during the hash, or now, hands it back.
    if !cut_off && !esc.settles() {
        let rec = Recovery { orphan, size, date };
        return Ok(Restoring::Stopped(Box::new(rec)));
    }
    match check {
        // Not there yet, as when the edits were made: no `changed since` line, the new one's.
        journal::Restore::Apply { .. } if still_absent => lines.push(new_line(&name)),
        journal::Restore::Apply { notes } => {
            lines.extend(notes.iter().map(|n| format!("{name} {n}")));
        }
        // A text check applies in every case (journal.rs); these are other kinds' answers, and
        // the kind was checked above.
        journal::Restore::Refuse { why } | journal::Restore::Unchecked { why } => {
            lines.push(format!("{name}: {why}"))
        }
        journal::Restore::Ask => lines.push(format!("{name}: {}", journal::ASK_PENDING)),
        journal::Restore::OtherKind(kind) => {
            lines.push(format!("{name}'s journal is the {} window's", kind.word()))
        }
    }
    let editor = Editor::restore(buffer, doubt);
    let journal = orphan.adopt().map_err(|e| with(&lines, e))?;
    let session = Session {
        label: label.map(str::to_string),
        host: gen.head.host.clone(),
        target: gen.head.path.clone(),
        baseline: match landed {
            Some((now, sha, id)) => {
                Baseline::of(&now, sha, id.filter(|_| edits.id.is_some() || new))
            }
            None => base_was,
        },
        cache: cache.to_path_buf(),
        journal_fs,
        backup: None,
        journal: Some(journal),
        keeping: None,
        not_kept: None,
        kept_add: edits.add,
        staging: None,
        absent,
        new,
    };
    Ok(Restoring::Restored(Box::new(Restored {
        editor,
        session,
        lines,
    })))
}

/// Discard (07 §3; ED-recover): a Save the journal records as cut off is settled first — its
/// record reconciled from fresh reads and acted on, which removes only what it proves was the
/// Save's own (its temp, its link, the version it displaced) and keeps and names any other
/// file; a record that cannot be read is reconciled too, as an unknown outcome that touches
/// nothing and says what to check — so nothing of the Save is left beside the file with no line
/// naming it. Then the journal is removed. What the owner must hear: the reconcile's line and
/// what it kept.
///
/// `esc` (ED-progress): the reconcile's reads stop at their next chunk once Esc came, and until
/// the settle begins (`esc.settle`) a stop hands the Recovery back untouched
/// ([`Discarding::Stopped`]); from there it runs to its end.
pub fn discard(
    rec: Recovery,
    fs: &mut dyn RemoteFs,
    label: Option<&str>,
    esc: &Stop<'_>,
) -> Result<Discarding> {
    let reconciled = rec.orphan.reconcile(&mut Look(fs, Some(esc.stop)));
    if !esc.settles() {
        return Ok(Discarding::Stopped(Box::new(rec)));
    }
    let orphan = rec.orphan;
    let mut lines = Vec::new();
    if let Some(r) = reconciled {
        let target = match &orphan.save {
            journal::SaveFile::Intent(intent) => intent.target.clone(),
            _ => String::new(),
        };
        let show = |p: &str| match label {
            Some(label) => format!("{label}:{p}"),
            None => p.to_string(),
        };
        lines.push(r.line.clone());
        lines.extend(act(fs, &r, &target, &show));
    }
    orphan.remove()?;
    Ok(Discarding::Done(lines))
}

#[cfg(test)]
pub(crate) mod tests;
