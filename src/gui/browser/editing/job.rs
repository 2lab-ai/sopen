//! What the editor runs on a worker (`.prd/12-editor.md` §9.1's "While it runs", §9.4, §9.5;
//! ED-progress), so no request holds the window's pass: Save, Overwrite and Save copy; the file
//! read again — §9.2's Reload, Ctrl/⌘+R, §9.4's re-read of a clean local editor; Restore and
//! Discard on the recovery row (`recover`). The image window's way (07 §10,
//! `gui::image::file::Saving`): one job at a time, its progress and its Cancel in a [`Ctl`] the
//! window and the worker share, what it came to polled each pass ([`Browser::editor_job_pass`]).
//!
//! - **What it takes.** A Save takes the session and the editor's `Origin` — the `Origin`'s
//!   connect at its first use (E14) and its probe are requests too — and saves a copy of the
//!   document ([`copy_of`]): the editor stays on screen with no edit, undo or redo meanwhile
//!   (E24), and once the copy was marked saved the editor is, its pieces being the ones the copy
//!   was made of. A read takes the `Origin` on a remote; Restore and Discard take it everywhere.
//!   Each comes back with what the job came to; a job whose editor went meanwhile closes its
//!   session as the editor would have.
//! - **Where Esc stops it** ([`Watched`], the connection a job runs on; `cut::Vetoed`'s way): a
//!   Save between its steps — at its temp's name, between the upload's chunks, after the upload,
//!   during today's re-read before the replace — up to the replace: where the staged step says
//!   the replace is next, or on the link route where the rename is the next request (its re-read
//!   comes after that step). Never a reconcile's read, which cut short would read as an unknown
//!   outcome, and nothing from the replace on. A stop that won leaves the file as it was and says
//!   so; one too late is said, and the Save goes to its end. A read stops between its chunks.
//!   Restore and Discard stop while their connection is made and during every read before their
//!   first change (`file::Stop`), the journal handed back untouched; from the settle on they run
//!   to the end.
//! - **While it runs** the status row (the recovery row, for Restore and Discard) says where it is
//!   and whether Esc still stops it; every exit waits for it (`EditView::leave`); the window is
//!   not settled, so a played key waits for it. A job that writes is a running Save for the
//!   window (`Browser::editor_hold`, `editor_writing`): a switch to another machine waits for it;
//!   and it is one of the window's leftovers, as a closed viewer's Save is, so the process does
//!   not end under it.

use super::*;
use crate::edit::buffer::{Buffer, Piece, Span};
use crate::gui::edit::Recover;
use crate::journal::{Keep, SaveIntent};
use crate::remote::{Cancelled, CreateError, Created, Entry, FileId, Guard, Like, Step, Uploaded};
use std::path::Path;
use std::sync::atomic::AtomicU8;

/// Where a job is, for its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Starting,
    Connecting,
    /// A reconcile's reads: a cut-off Save of the session, or a journal's.
    Settling,
    /// The local part of a Save: the journal, the backup, the staged copy.
    Preparing,
    Uploading,
    /// Today's re-read before the replace (§9.1 step 3).
    Checking,
    Replacing,
    /// After the replace: the link check, or what the exchange displaced (§9.1 step 5).
    Verifying,
    /// Overwrite's read of the file as it is now (E23).
    Fetching,
    Reading,
    /// Restore's check of the file as it is now (§9.5).
    Restoring,
    /// Discard removing the journal.
    Removing,
}

const STAGES: [Stage; 12] = [
    Stage::Starting,
    Stage::Connecting,
    Stage::Settling,
    Stage::Preparing,
    Stage::Uploading,
    Stage::Checking,
    Stage::Replacing,
    Stage::Verifying,
    Stage::Fetching,
    Stage::Reading,
    Stage::Restoring,
    Stage::Removing,
];

/// `done` of `total`, in whole per cent.
fn percent(done: u64, total: u64) -> u64 {
    (u128::from(done.min(total)) * 100 / u128::from(total.max(1))) as u64
}

/// A job's progress and its Cancel, shared by the window and the job's worker — the image
/// window's `Saving` (`gui::image::file`): Esc stops the job up to where what it cannot take
/// back is next; from there a stop is refused and the job runs to its end.
#[derive(Debug, Default)]
pub(crate) struct Ctl {
    stage: AtomicU8,
    /// 0: open; 1: stopped; 2: past where Esc stops it.
    decision: AtomicU8,
    /// Set once a stop won: what every transfer of the job looks at.
    stop: AtomicBool,
    /// A Save's reads stop too, from its first step to its replace — never a reconcile's.
    reads: AtomicBool,
    /// The job ended on the stop: a point where it looks at Esc — or a read it cut short —
    /// refused to go on. Not the same as a stop that won: a job can still fail for its own
    /// reason (a reconcile's unknown outcome, which is never cut short) after Esc.
    halted: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
    /// The file's size as the session last knew it: what a whole read of it is out of.
    whole: AtomicU64,
}

impl Ctl {
    pub(super) fn set(&self, stage: Stage, total: u64) {
        self.stage.store(stage as u8, Ordering::SeqCst);
        self.done.store(0, Ordering::SeqCst);
        self.total.store(total, Ordering::SeqCst);
    }

    fn stage(&self) -> Stage {
        let at = usize::from(self.stage.load(Ordering::SeqCst));
        STAGES.get(at).copied().unwrap_or(Stage::Starting)
    }

    pub(super) fn set_whole(&self, size: u64) {
        self.whole.store(size, Ordering::SeqCst);
    }

    pub(super) fn whole(&self) -> u64 {
        self.whole.load(Ordering::SeqCst)
    }

    /// Esc: stops the job, unless what it cannot take back is next — whether the stop won.
    pub(crate) fn cancel(&self) -> bool {
        match (self.decision).compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => {
                self.stop.store(true, Ordering::SeqCst);
                true
            }
            Err(now) => now == 1,
        }
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.decision.load(Ordering::SeqCst) == 1
    }

    /// Esc can still stop it.
    pub(crate) fn stoppable(&self) -> bool {
        self.decision.load(Ordering::SeqCst) == 0
    }

    /// What cannot be taken back has begun (the replace, the settle): nothing stops it now.
    pub(super) fn committed(&self) -> bool {
        self.decision.load(Ordering::SeqCst) == 2
    }

    /// What cannot be taken back is next, unless the job was stopped: whether it goes ahead.
    pub(super) fn commit(&self) -> bool {
        match (self.decision).compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => true,
            Err(now) => now == 2,
        }
    }

    /// A point where the job looks at Esc: `true`, it was stopped and ends here.
    pub(super) fn halt(&self) -> bool {
        let stopped = self.cancelled();
        if stopped {
            self.halted.store(true, Ordering::SeqCst);
        }
        stopped
    }

    pub(super) fn halted(&self) -> bool {
        self.halted.load(Ordering::SeqCst)
    }

    /// What every transfer of the job looks at: set once a stop won.
    pub(super) fn stop_flag(&self) -> &AtomicBool {
        &self.stop
    }

    /// `done` bytes of what moves now, of `total` where it says (0: as it was).
    fn moved(&self, done: u64, total: u64) {
        self.done.store(done, Ordering::SeqCst);
        if total > 0 {
            self.total.store(total, Ordering::SeqCst);
        }
    }

    /// A whole read of a file begins, its bytes counted from 0: before a Save's first step it is
    /// a reconcile's, and the first after its replace checks what the replace displaced.
    fn reading(&self) {
        let whole = self.whole();
        match self.stage() {
            Stage::Starting | Stage::Connecting | Stage::Preparing => self.set(Stage::Settling, 0),
            Stage::Replacing => self.set(Stage::Verifying, whole),
            stage @ (Stage::Checking | Stage::Verifying | Stage::Restoring) => {
                self.set(stage, whole)
            }
            _ => self.moved(0, 0),
        }
    }

    /// Where the job is, as words: `uploading 50.0 MB…`, `re-reading the file 37 % (18.5 of
    /// 50.0 MB)`.
    fn words(&self) -> String {
        let (done, total) = (
            self.done.load(Ordering::SeqCst),
            self.total.load(Ordering::SeqCst),
        );
        let what = match self.stage() {
            Stage::Starting => "starting",
            Stage::Connecting => "connecting",
            Stage::Settling => "checking an interrupted save",
            Stage::Preparing => "preparing the edit",
            // The upload's own count is the file layer's (no bytes are told through it).
            Stage::Uploading => return format!("uploading {}…", crate::human(total)),
            Stage::Checking => "re-reading the file",
            Stage::Replacing => "replacing the file",
            Stage::Verifying => "checking what it replaced",
            Stage::Fetching => "reading the file as it is now",
            Stage::Reading => "reading",
            Stage::Restoring => "checking the file",
            Stage::Removing => "deleting the kept edits",
        };
        let amount = match (done, total) {
            (0, 0) => return format!("{what}…"),
            (done, 0) => crate::human(done),
            (done, total) => format!(
                "{} % ({})",
                percent(done, total),
                crate::remote::patch::part_of(done.min(total), total)
            ),
        };
        match self.stage() {
            // A read again's line names it already (`reading notes.txt again — 37 % (…)`).
            Stage::Reading => amount,
            _ => format!("{what} {amount}"),
        }
    }

    /// The job's line: `what` it is, where it is and whether Esc still stops it — `late` once it
    /// no longer does — then `after` (what waits for it), the part a narrow row cuts first:
    /// `saving — uploading 50.0 MB… · Esc stops it · editing resumes when the save is done`.
    pub(super) fn line(&self, what: &str, late: &str, after: Option<&str>) -> String {
        let now = if self.cancelled() {
            "stopping…".to_string()
        } else if self.stoppable() {
            format!("{} · Esc stops it", self.words())
        } else {
            format!("{} · {late}", self.words())
        };
        match after {
            Some(after) => format!("{what} — {now} · {after}"),
            None => format!("{what} — {now}"),
        }
    }
}

/// The connection a job runs on (`cut::Vetoed`'s way): every call goes to the editor's `Origin`,
/// what moves counted for the line, and Esc ([`Ctl`]) looked at only where a stop changes
/// nothing — the upload between its chunks, a Save's reads from its first step to its replace
/// (`Ctl::reads`), Overwrite's read of the file. The replace itself (the rename, the exchange)
/// goes only once nothing stopped the job, and nothing stops it after. A link is never refused
/// on a stop: a link refused goes on unguarded. Every call a file layer answers itself —
/// `exchange` and `file_id` among them, without which a local Save would go unguarded — is
/// passed on.
pub(super) struct Watched<'a> {
    inner: &'a mut dyn RemoteFs,
    ctl: &'a Ctl,
    /// Save copy: the upload is all Esc stops — and not even that where it is the publishing
    /// itself (no links: the file is written under its new name).
    copy: bool,
}

impl<'a> Watched<'a> {
    pub(super) fn new(inner: &'a mut dyn RemoteFs, ctl: &'a Ctl, copy: bool) -> Self {
        Watched { inner, ctl, copy }
    }
}

impl crate::remote::IntoBoxed for Watched<'_> {
    fn into_boxed(self: Box<Self>) -> Box<dyn RemoteFs + Send> {
        unreachable!("a job's connection is never handed over")
    }
}

impl RemoteFs for Watched<'_> {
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
    fn list_entries(&mut self, path: &str) -> Result<Vec<Entry>> {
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
        let ctl = self.ctl;
        ctl.reading();
        let mut count = |n: u64| {
            ctl.moved(n, 0);
            progress(n)
        };
        // A Save's reads from its first step until the replace is decided are cut short by Esc —
        // one that won before the read began too: its first chunk is refused.
        if ctl.reads.load(Ordering::SeqCst) && !ctl.committed() {
            let mut until = file::Until::new(out, Some(ctl.stop_flag()));
            let got = self.inner.read_to(path, &mut until, &mut count);
            if got.is_err() {
                ctl.halt();
            }
            return got;
        }
        self.inner.read_to(path, out, &mut count)
    }
    fn create_from(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
    ) -> std::result::Result<Uploaded, CreateError> {
        let ctl = self.ctl;
        ctl.set(
            Stage::Uploading,
            std::fs::metadata(local).map_or(0, |m| m.len()),
        );
        let stopped = |created| CreateError::new(created, anyhow!(Cancelled));
        if self.copy && !self.inner.can_link() {
            // The write is the publishing: decided now, and never stopped.
            if !ctl.commit() {
                ctl.halt();
                return Err(stopped(Created::No));
            }
            return self.inner.create_from(local, path, like);
        }
        if ctl.halt() {
            return Err(stopped(Created::No));
        }
        let up = (self.inner).create_from_stoppable(local, path, like, &|| ctl.halt())?;
        // Save copy's temp is whole: what follows is its publishing.
        if self.copy && !ctl.commit() {
            ctl.halt();
            return Err(stopped(Created::Yes));
        }
        Ok(up)
    }
    fn create_from_stoppable(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
        stop: &dyn Fn() -> bool,
    ) -> std::result::Result<Uploaded, CreateError> {
        let ctl = self.ctl;
        (self.inner).create_from_stoppable(local, path, like, &|| stop() || ctl.halt())
    }
    fn set_mode(&mut self, path: &str, mode: u32) -> Result<()> {
        self.inner.set_mode(path, mode)
    }
    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        // The link route's replace: its re-read is behind it, the rename next.
        if !self.ctl.commit() {
            self.ctl.halt();
            bail!(Cancelled);
        }
        if self.ctl.stage() == Stage::Checking {
            self.ctl.set(Stage::Replacing, 0);
        }
        self.inner.rename_over(from, to)
    }
    fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
        self.inner.link_new(from, to)
    }
    fn can_link(&self) -> bool {
        self.inner.can_link()
    }
    fn can_replace(&self) -> bool {
        self.inner.can_replace()
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.inner.remove(path)
    }
    fn hash_check_limit(&self) -> u64 {
        self.inner.hash_check_limit()
    }
    fn exchange(&mut self, a: &str, b: &str) -> Result<()> {
        if !self.ctl.commit() {
            self.ctl.halt();
            bail!(Cancelled);
        }
        self.inner.exchange(a, b)
    }
    fn file_id(&mut self, path: &str) -> Result<Option<(FileId, u64)>> {
        self.inner.file_id(path)
    }
    fn sync_dir(&mut self, dir: &str) -> Result<()> {
        self.inner.sync_dir(dir)
    }
    fn move_new(&mut self, from: &str, to: &str) -> Result<()> {
        self.inner.move_new(from, to)
    }
    fn fetch(
        &mut self,
        remote: &str,
        local: &Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Stat> {
        // Overwrite's read of the file as it is now (E23): nothing is changed yet, so Esc stops
        // it, the partial copy removed.
        let ctl = self.ctl;
        ctl.set(Stage::Fetching, 0);
        let mut told = |done, total| {
            ctl.moved(done, total);
            progress(done, total)
        };
        let got = (self.inner).fetch_cancellable(remote, local, &mut told, &ctl.stop);
        if got.as_ref().is_err_and(crate::remote::is_cancelled) {
            ctl.halt();
        }
        got
    }
}

/// A copy of `ed`'s document for a Save's worker, as Restore rebuilds one (`Buffer::restore`):
/// the same original, the add buffer's bytes in their numbering, the same pieces — saved when
/// the editor is, so the Save keeps the journal as it would have kept the editor's. `None` where
/// the buffer would not take its own pieces.
fn copy_of(ed: &Editor) -> Option<Editor> {
    let b = ed.buffer();
    let mut add = Vec::with_capacity(b.add_len() as usize);
    for chunk in b.add_chunks(0..b.add_len()) {
        add.extend_from_slice(chunk);
    }
    let spans: Vec<Span> = b.pieces().iter().map(|p| b.span(p)).collect();
    let buffer = Buffer::restore(b.original().clone(), b.generation(), add, &spans).ok()?;
    // No decode pass: the copy is saved, never typed in (E37's question is the editor's).
    let none = Doubt {
        guessed: false,
        undecodable: 0,
    };
    let mut copy = Editor::restore(buffer, none);
    if b.is_saved() {
        copy.mark_saved();
    }
    Some(copy)
}

/// What a job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Save,
    Overwrite,
    Copy,
    Read(Again),
    Recover(Recover),
}

/// Why the file is read again (§9.2, §9.4): unsaved edits it drops go with the journal once it
/// lands (`Session::reload`), or the clean text it replaces starts a new original
/// (`Session::reread`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Again {
    /// The conflict dialog's Reload.
    Reload,
    /// Ctrl/⌘+R's close prompt, Discard.
    Discarded,
    /// Ctrl/⌘+R with nothing unsaved, or once the Save it waited for landed.
    Reread,
    /// §9.4: a clean local editor's file changed on disk.
    Changed,
}

/// The job running on the editor's worker.
pub(crate) struct Job {
    pub(super) what: What,
    rx: Receiver<Done>,
    pub(super) ctl: Arc<Ctl>,
    /// The document's pieces when a Save went out: marked saved once it lands only while they
    /// still are.
    pieces: Vec<Piece>,
}

impl Job {
    /// A job of `what`, its line read from `ctl`: the worker sends what it came to on the sender.
    pub(super) fn new(what: What, ctl: Arc<Ctl>, pieces: Vec<Piece>) -> (Job, mpsc::Sender<Done>) {
        let (tx, rx) = mpsc::channel();
        let job = Job {
            what,
            rx,
            ctl,
            pieces,
        };
        (job, tx)
    }

    /// It writes — a Save, Save copy, Restore or Discard (which settle a cut-off Save) — so a
    /// close or a switch waits for it; a read again changes nothing until it lands.
    pub(super) fn writes(&self) -> bool {
        !matches!(self.what, What::Read(_))
    }
}

/// What a job came to, with what it took.
pub(super) enum Done {
    Saved {
        session: Session,
        fs: Origin,
        marked: bool,
        result: Result<Saved>,
    },
    Copied {
        session: Session,
        fs: Origin,
        result: Result<String>,
    },
    Read {
        fs: Option<Origin>,
        result: Result<Read>,
    },
    Recovered(recover::Ended),
}

/// The `Origin`'s connection for a job, made now if it is not (E14).
fn connect<'a>(origin: &'a mut Origin, ctl: &Ctl) -> Result<&'a mut dyn RemoteFs> {
    ctl.set(Stage::Connecting, 0);
    (origin.fs()).map_err(|why| anyhow!(crate::stream::explain(&why)))
}

/// A Save or Overwrite on the worker: its steps watched (each heard after the journal recorded
/// it), so Esc stops it at its temp's name, after the upload, at the link — and decides there
/// whether the replace goes, where the staged step says it is next. On the link route that step
/// comes before today's re-read: the rename decides it there ([`Watched::rename_over`]).
fn save(
    origin: &mut Origin,
    session: &mut Session,
    copy: &mut Editor,
    ctl: &Ctl,
    overwrite: bool,
) -> Result<Saved> {
    let conn = connect(origin, ctl)?;
    if ctl.halt() {
        bail!(Cancelled);
    }
    ctl.set(Stage::Preparing, 0);
    let mut fs = Watched::new(conn, ctl, false);
    let mut linked = false;
    let mut observe = |guard: &Guard<'_>, _: Option<&SaveIntent>| -> Result<()> {
        // From the first step on a read is today's check, before the replace or after it.
        ctl.reads.store(true, Ordering::SeqCst);
        match guard {
            Guard::Linked { .. } => linked = true,
            Guard::Step(Step::Written { .. }) => ctl.set(Stage::Checking, ctl.whole()),
            Guard::Step(Step::Staged { .. }) if !linked => {
                if !ctl.commit() {
                    ctl.halt();
                    bail!(Cancelled);
                }
                ctl.set(Stage::Replacing, 0);
                return Ok(());
            }
            Guard::Committed { .. } => ctl.set(Stage::Verifying, ctl.whole()),
            _ => {}
        }
        if ctl.halt() {
            bail!(Cancelled);
        }
        Ok(())
    };
    let stop = ctl.stop_flag();
    let saved = match overwrite {
        false => session.save_with(copy, &mut fs, &mut observe, stop),
        true => session.overwrite_with(copy, &mut fs, &mut observe, stop),
    };
    halted_by(saved, ctl)
}

/// A job's result, the stop that ended it counted as one: the model's own checks of the stop
/// (before the backup, the staging, Overwrite's read) end it with a bare `Cancelled`.
fn halted_by<T>(got: Result<T>, ctl: &Ctl) -> Result<T> {
    if got.as_ref().is_err_and(crate::remote::is_cancelled) && ctl.cancelled() {
        ctl.halt();
    }
    got
}

/// Save copy on the worker: Esc stops its upload, where the upload is not the publishing.
fn save_copy(
    origin: &mut Origin,
    session: &mut Session,
    copy: &Editor,
    ctl: &Ctl,
) -> Result<String> {
    let conn = connect(origin, ctl)?;
    if ctl.halt() {
        bail!(Cancelled);
    }
    ctl.set(Stage::Preparing, 0);
    let made = session.save_copy(copy, &mut Watched::new(conn, ctl, true), ctl.stop_flag());
    halted_by(made, ctl)
}

/// The file read again on the worker (§9.2, §9.4): over the `Origin` on a remote (`origin`),
/// from the disk here; Esc stops it between its chunks.
fn read(
    origin: Option<&mut Origin>,
    path: &str,
    encoding: crate::encoding::Encoding,
    ctl: &Ctl,
) -> Result<Read> {
    let conn = match origin {
        Some(origin) => Some(connect(origin, ctl)?),
        None => None,
    };
    if ctl.halt() {
        bail!(Cancelled);
    }
    ctl.set(Stage::Reading, 0);
    let progress = |done, total| ctl.moved(done, total);
    read_again(conn, path, encoding, &progress, &ctl.stop)
}

/// How a Save or Save copy that did not land ends on the status row (ED-progress). A stop known
/// to be clean — the job halted on Esc, did not panic, left nothing of its own beside the file
/// and no staged copy in the cache — says `clean` (what is as it was). Otherwise its own line
/// stays — a panic's, a failure's, or the stop with what it could not remove — and every file
/// of its own it left beside the file is named ([`file::NotSaved::left`]).
fn ended(view: &mut EditView, why: &anyhow::Error, ctl: &Ctl, clean: String) {
    let typed = why.downcast_ref::<file::NotSaved>();
    let left = typed.map(|n| n.left.as_slice()).unwrap_or_default();
    let staged = typed.and_then(|n| n.staged.as_deref());
    let stop = ctl.halted() && why.downcast_ref::<Panicked>().is_none();
    if stop && left.is_empty() && staged.is_none() {
        view.gave_up();
        view.say(Said::Warned(clean));
        return;
    }
    let (them, is) = match left {
        [_] => ("it", "is"),
        _ => ("them", "are"),
    };
    let beside = format!(
        "{} {is} left beside the file — remove {them} by hand",
        left.join(", ")
    );
    let line = match (stop, left.is_empty()) {
        (true, false) => format!("stopped, but {beside} ({why:#})"),
        (true, true) => format!(
            "{clean} — its staged copy stays at {} (it could not be removed)",
            staged.map_or_else(String::new, |p| p.display().to_string())
        ),
        // What is left first: the failure's own line can be long.
        (false, false) => format!("{beside}; {why:#}"),
        (false, true) => format!("{why:#}"),
    };
    view.not_saved(line);
}

/// A worker's operation that panicked (ED-progress): its line, typed, so a stop that came
/// with it never hides it ([`ended`]).
#[derive(Debug)]
struct Panicked(String);

impl std::fmt::Display for Panicked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Panicked {}

/// A worker's operation that panicked, as words (ED-progress): what it took is handed back all
/// the same, with this.
pub(super) fn panic_words(payload: &(dyn std::any::Any + Send)) -> String {
    (payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic".to_string())
}

/// A Save, Overwrite or Save copy (`what`) whose operation panicked: a failure, typed
/// ([`Panicked`]). A Save says whether the replace had begun — then it may have landed — and
/// that the next Save checks first (its record, if one was begun, stays in the journal). Save
/// copy keeps no record and replaces nothing: it says what may be left beside the file.
fn save_panicked(payload: &(dyn std::any::Any + Send), ctl: &Ctl, what: What) -> anyhow::Error {
    let why = panic_words(payload);
    let line = match (what, ctl.committed()) {
        (What::Copy, _) => format!(
            "Save copy stopped unexpectedly ({why}); the file was not touched — a part-made copy \
             or its temporary file may be left beside it"
        ),
        (_, true) => format!(
            "the save stopped unexpectedly ({why}) after it began to replace the file: whether it \
             landed is not known — the next Save checks it first"
        ),
        (_, false) => format!(
            "the save stopped unexpectedly ({why}) before anything was replaced; the next Save \
             checks what it left first"
        ),
    };
    anyhow::Error::new(Panicked(line))
}

/// The tests' hold on a job's result (`Around::hold_results`): its worker waits there while it
/// is on, its operation done, before it sends — at most 20 s; `reached` counts the workers that
/// came to it.
#[derive(Default)]
pub(crate) struct Hold {
    pub(crate) on: AtomicBool,
    pub(crate) reached: AtomicU64,
}

/// A job's worker at the tests' hold ([`Hold`]).
pub(super) fn hold(gate: &Gate) {
    let Some(gate) = gate else { return };
    gate.reached.fetch_add(1, Ordering::SeqCst);
    let t = std::time::Instant::now();
    while gate.on.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A hold on a job's result, the tests' (`None` in the product).
pub(super) type Gate = Option<Arc<Hold>>;

impl Browser {
    /// The editor's file as the status rows name it (`host:/abs`).
    pub(super) fn editing_shown(&self) -> Option<String> {
        let e = self.editing.as_ref()?;
        Some(show(self.label.as_deref(), &e.abs))
    }

    /// Whether a job of the editor's runs (the tests' look).
    #[cfg(test)]
    pub(crate) fn editing_busy(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| e.job.is_some())
    }

    /// The tests' hold on the next jobs' results.
    pub(super) fn results_gate(&self) -> Gate {
        #[cfg(test)]
        return self.ed.hold_results.clone();
        #[cfg(not(test))]
        None
    }

    /// A job that writes is one of the window's leftovers too (its `Closing`, as a closed
    /// viewer's Save is): a window that goes away under it hands it to the run's end, which waits
    /// for it ([`Leftovers::finish`]). While the window lives, its own `writing_here` names it.
    pub(super) fn editor_leftover(&mut self, handle: std::thread::JoinHandle<()>, file: String) {
        let mut handle = Some(handle);
        let settle = move |wait: bool| -> Option<Outcome> {
            let ended = handle.as_ref().is_none_or(|h| h.is_finished());
            if !ended && !wait {
                return None;
            }
            if let Some(h) = handle.take() {
                let _ = h.join();
            }
            Some(Outcome::default())
        };
        self.leftover.borrow_mut().closing.push(Closing {
            settle: Box::new(settle),
            hold: None,
            file,
            ending: None,
        });
    }

    /// Save (§9.1) — or Overwrite after a conflict (E23) — on the editor's worker; what it came
    /// to is [`Browser::editor_job_pass`]'s (§9.3).
    pub(super) fn editor_save(&mut self, ctx: &egui::Context, overwrite: bool) {
        let file = self.editing_shown().unwrap_or_default();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if e.job.is_some() {
            return;
        }
        let (Some(session), Some(_)) = (e.session.as_mut(), e.fs.as_ref()) else {
            return;
        };
        // The edits kept first, as before any Save (§9.5).
        let _ = session.keep(e.view.editor());
        let Some(copy) = copy_of(e.view.editor()) else {
            e.view
                .not_saved("the document could not be copied for its Save".to_string());
            return;
        };
        let (Some(session), Some(fs)) = (e.session.take(), e.fs.take()) else {
            return;
        };
        let ctl = Arc::new(Ctl::default());
        ctl.set_whole(session.baseline().size);
        let doc = e.view.editor().buffer();
        let was = doc.is_saved();
        let what = match overwrite {
            true => What::Overwrite,
            false => What::Save,
        };
        let (job, tx) = Job::new(what, ctl.clone(), doc.pieces().to_vec());
        e.view.set_running(true);
        e.job = Some(job);
        let gate = self.results_gate();
        let waker = ctx.clone();
        let handle = std::thread::spawn(move || {
            let (mut session, mut fs, mut copy) = (session, fs, copy);
            // The session and the `Origin` stay out of the unwind: a panic in the Save is a
            // failure that hands them back.
            let run = std::panic::AssertUnwindSafe(|| {
                save(&mut fs, &mut session, &mut copy, &ctl, overwrite)
            });
            let result = match std::panic::catch_unwind(run) {
                Ok(result) => result,
                Err(p) => {
                    session.save_interrupted();
                    Err(save_panicked(p.as_ref(), &ctl, what))
                }
            };
            let marked = !was && copy.buffer().is_saved() && result.is_ok();
            hold(&gate);
            let done = Done::Saved {
                session,
                fs,
                marked,
                result,
            };
            // The editor went meanwhile: its session closes as the editor's would (§9.5).
            if let Err(mpsc::SendError(Done::Saved { session, .. })) = tx.send(done) {
                session.close(&copy);
            }
            waker.request_repaint();
        });
        self.editor_leftover(handle, file);
    }

    /// Save copy (07 §6): a new file beside it, on the editor's worker.
    pub(super) fn editor_save_copy(&mut self, ctx: &egui::Context) {
        let file = self.editing_shown().unwrap_or_default();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if e.job.is_some() || e.session.is_none() || e.fs.is_none() {
            return;
        }
        let Some(copy) = copy_of(e.view.editor()) else {
            e.view
                .not_saved("the document could not be copied for its Save".to_string());
            return;
        };
        let (Some(session), Some(fs)) = (e.session.take(), e.fs.take()) else {
            return;
        };
        let ctl = Arc::new(Ctl::default());
        let (job, tx) = Job::new(What::Copy, ctl.clone(), Vec::new());
        e.view.set_running(true);
        e.job = Some(job);
        let gate = self.results_gate();
        let waker = ctx.clone();
        let handle = std::thread::spawn(move || {
            let (mut session, mut fs) = (session, fs);
            let run =
                std::panic::AssertUnwindSafe(|| save_copy(&mut fs, &mut session, &copy, &ctl));
            let result = match std::panic::catch_unwind(run) {
                Ok(result) => result,
                Err(p) => {
                    session.save_interrupted();
                    Err(save_panicked(p.as_ref(), &ctl, What::Copy))
                }
            };
            hold(&gate);
            let done = Done::Copied {
                session,
                fs,
                result,
            };
            if let Err(mpsc::SendError(Done::Copied { session, .. })) = tx.send(done) {
                session.close(&copy);
            }
            waker.request_repaint();
        });
        self.editor_leftover(handle, file);
    }

    /// The file read again in place, on the editor's worker (§9.2's Reload, Ctrl/⌘+R, §9.4's
    /// re-read): on a remote over the editor's `Origin`, here from the disk. Until it lands the
    /// text is as it was, and a read stopped or failed leaves it so.
    pub(super) fn editor_read_again(&mut self, ctx: &egui::Context, again: Again) {
        let remote = self.label.is_some();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if e.job.is_some() {
            return;
        }
        let Some(session) = e.session.as_ref() else {
            return;
        };
        let path = session.target().to_string();
        let encoding = e.view.editor().buffer().encoding();
        let fs = match remote {
            true => match e.fs.take() {
                Some(fs) => Some(fs),
                None => return,
            },
            false => None,
        };
        let ctl = Arc::new(Ctl::default());
        let (job, tx) = Job::new(What::Read(again), ctl.clone(), Vec::new());
        e.view.set_running(true);
        e.job = Some(job);
        let gate = self.results_gate();
        let waker = ctx.clone();
        std::thread::spawn(move || {
            let mut fs = fs;
            let run = std::panic::AssertUnwindSafe(|| read(fs.as_mut(), &path, encoding, &ctl));
            let result = (std::panic::catch_unwind(run)).unwrap_or_else(|p| {
                let why = panic_words(p.as_ref());
                let line = format!("the read stopped unexpectedly ({why})");
                Err(anyhow::Error::new(Panicked(line)))
            });
            hold(&gate);
            let _ = tx.send(Done::Read { fs, result });
            waker.request_repaint();
        });
    }

    /// The editor's job, each pass (ED-progress): what it came to once it has; else Esc, where
    /// the edit window has the keyboard and nothing over it asks, stops it where it still can be,
    /// and another pass comes soon, for its line.
    pub(super) fn editor_job_pass(&mut self, ctx: &egui::Context) {
        // A file operation's question, a viewer over the editor (the Git tab's diff) or F1's help
        // takes its own Esc.
        let held =
            self.ops.holds_keyboard() || self.viewer.is_some() || crate::gui::help::is_open(ctx);
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let Some(job) = e.job.as_ref() else {
            return;
        };
        // No edit while it runs, whatever ended meanwhile (a Save As modal's end clears it).
        e.view.set_running(true);
        // Esc first — in the pass the job lands in too, so it never leaves the editor: Esc meant
        // the job.
        let here = e.focus == Focus::Text && !e.view.asking() && e.save_as.is_none() && !held;
        let esc = |i: &mut egui::InputState| keys::take(i, Key::Escape, keys::Mods::None);
        if here && ctx.input_mut(esc) {
            job.ctl.cancel();
        }
        match job.rx.try_recv() {
            Ok(done) => {
                let job = e.job.take().expect("polled");
                self.editor_job_landed(ctx, job, done);
                return;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                // The worker ended with no word (it panicked outside its operation): what it
                // took is gone with it.
                e.job = None;
                e.view.set_running(false);
                e.view.recover_done();
                e.view.not_saved(
                    "the editor's worker stopped without a result — Save As… keeps your text"
                        .to_string(),
                );
                return;
            }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// A running job's line, each pass before the editor is drawn (§9.1's "While it runs"):
    /// where it is and whether Esc still stops it — on the status row, or on the recovery row
    /// whose Restore or Discard runs.
    pub(super) fn editor_job_line(&mut self) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let Some(job) = e.job.as_ref() else {
            return;
        };
        let late = "it can no longer be stopped";
        let line = match job.what {
            // §9.1's line, `saving — editing resumes when the save is done` (or that the editor
            // goes on then, an exit waiting), with where the Save is between its two halves.
            What::Save | What::Overwrite | What::Copy => {
                let words = e.view.while_saving();
                let after = words.strip_prefix("saving — ");
                job.ctl.line("saving", late, after)
            }
            What::Read(_) => job
                .ctl
                .line(&format!("reading {} again", e.name), late, None),
            What::Recover(answer) => {
                let what = match answer {
                    Recover::Discard => "discarding",
                    _ => "restoring",
                };
                (e.view).recover_busy(job.ctl.line(what, "it runs to the end", None));
                return;
            }
        };
        e.view.say(Said::Warned(line));
    }

    /// What the job came to: the parts it took back where they were, and its result as the
    /// editor shows it; then a look asked for while it ran (§9.4).
    fn editor_job_landed(&mut self, ctx: &egui::Context, job: Job, done: Done) {
        match done {
            Done::Saved {
                session,
                fs,
                marked,
                result,
            } => self.editor_saved(ctx, &job, (session, fs, marked), result),
            Done::Copied {
                session,
                fs,
                result,
            } => self.editor_copied(ctx, &job, (session, fs), result),
            Done::Read { fs, result } => self.editor_read(ctx, &job, fs, result),
            Done::Recovered(ended) => self.recovery_ended(ctx, ended),
        }
        if self
            .editing
            .as_mut()
            .is_some_and(|e| std::mem::take(&mut e.look_again))
        {
            self.editor_look(ctx);
        }
    }

    /// A Save's end (§9.3): the copy was marked saved, so the editor is — its document being the
    /// one the copy was made of — the journal told, then what landed, stopped or failed.
    fn editor_saved(
        &mut self,
        ctx: &egui::Context,
        job: &Job,
        (mut session, fs, marked): (Session, Origin, bool),
        result: Result<Saved>,
    ) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        e.fs = Some(fs);
        if marked && e.view.editor().buffer().pieces() == job.pieces.as_slice() {
            e.view.editor_mut().mark_saved();
        }
        let keep = session.keep(e.view.editor());
        e.view.set_keep(keep);
        e.session = Some(session);
        match result {
            Ok(saved) => {
                let written = matches!(saved, Saved::Written { .. });
                e.view.landed(&saved);
                if written {
                    e.saved = true;
                    self.editor_files_changed(ctx);
                }
            }
            Err(why) => {
                let clean = format!("stopped: nothing was written; {} is as it was", e.name);
                ended(&mut e.view, &why, &job.ctl, clean);
            }
        }
    }

    /// Save copy's end.
    fn editor_copied(
        &mut self,
        ctx: &egui::Context,
        job: &Job,
        (session, fs): (Session, Origin),
        result: Result<String>,
    ) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        (e.session, e.fs) = (Some(session), Some(fs));
        match result {
            Ok(path) => {
                e.view.elsewhere(format!("saved a copy at {path}"));
                self.editor_files_changed(ctx);
            }
            Err(why) => {
                let clean = format!("stopped: no copy was made; {} is as it was", e.name);
                ended(&mut e.view, &why, &job.ctl, clean);
            }
        }
    }

    /// A read again's end: the text replaced at the caret's place (Reload's journal gone with
    /// the edits; a clean text's re-read a new original, §9.5) — or, stopped or failed, the text
    /// as it was, saying so. An exit that waited for it is asked for again.
    fn editor_read(
        &mut self,
        ctx: &egui::Context,
        job: &Job,
        fs: Option<Origin>,
        result: Result<Read>,
    ) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if let Some(fs) = fs {
            e.fs = Some(fs);
        }
        let What::Read(again) = job.what else {
            return;
        };
        let name = e.name.clone();
        let stopped = || {
            Said::Warned(format!(
                "stopped: {name} was not read again — the text is as it was"
            ))
        };
        // A clean text's re-read replaces only a text still clean (§9.4): nothing typed
        // meanwhile is dropped unasked.
        let clean = e.view.editor().buffer().is_saved();
        let said = match (result, e.session.as_mut()) {
            // A panic's own line, whatever came with it: nothing landed.
            (Err(why), _) if why.downcast_ref::<Panicked>().is_some() => {
                Said::Refused(format!("{why:#}"))
            }
            // Esc won — before or after the read's last chunk (a local read hashes after it):
            // nothing lands. The stop and this are both the window's.
            (_, _) if job.ctl.cancelled() => stopped(),
            (Ok(_), Some(_)) if matches!(again, Again::Reread | Again::Changed) && !clean => {
                Said::Warned(format!(
                    "{name} was read again, but the text changed meanwhile — not replaced; \
                     Ctrl+R reads it again"
                ))
            }
            (Ok(read), Some(session)) => {
                let caret = e.view.editor().caret();
                let doubt = Doubt::of(&read.original, false);
                match again {
                    Again::Reload | Again::Discarded => {
                        session.reload(e.view.editor_mut(), read, doubt);
                        e.view.set_keep(Keep::Clean);
                    }
                    Again::Reread | Again::Changed => {
                        session.reread(e.view.editor_mut(), read, doubt)
                    }
                }
                let len = e.view.editor().buffer().len();
                e.view.editor_mut().place(caret.min(len), false);
                e.seen = None;
                Said::Warned("undo history cleared — the file was read again".to_string())
            }
            (Ok(_), None) => Said::Refused(format!("{name} was read again, but not kept")),
            (Err(why), _) if again == Again::Changed => Said::Warned(format!(
                "{name} changed on disk; reading it again failed: {} — Save will ask",
                why.root_cause()
            )),
            (Err(why), _) => Said::Refused(format!("{why:#}")),
        };
        e.view.set_running(false);
        e.view.say(said);
        if let Some(exit) = e.view.take_waiting() {
            self.editor_leave(ctx, exit);
        }
    }
}

#[cfg(test)]
mod tests;
