//! xtools's editor in the file browser (`.prd/12-editor.md` §6, §5's binding, §9.3–§9.4, §9.6;
//! ED-layout): F4 on a text file opens [`EditView`] in the preview's place, the active list
//! narrowed into a column at the left with its Dir and Git tabs (02 §3.1 rule 1a,
//! [`view::target`]).
//!
//! - **Opening** ([`Browser::start_editor`]): §6.2's refusals from what is known at once — a name
//!   that is not text, an entry that is no regular file, a size over 256 MiB, nothing read —
//!   then the whole read on a worker: here `edit::file::read_local`; on a remote a `Bulk` reader
//!   of the opening's stream into `edit::file::read_stream` ([`read_streamed`], E14) — the
//!   stream of the preview on screen or of the Enter viewer F4 was pressed in, never taken from
//!   it, so the blocks it cached are not fetched again (E15) and a read that fails or is
//!   cancelled leaves it as it was; with none, one opened as an opening opens it, on the
//!   connection that followed the link, stat'ed the file and sniffed its head, and closed with
//!   the read. It takes at most the size of the version the stream reads, a file that changes
//!   under it is refused, and Esc is looked at between its reads and while one waits. A read
//!   that fails or is cancelled gives back the viewer F4 was pressed in; a second read, the
//!   window's close and its drop cancel one on its way. The editor opens with the keyboard; the
//!   active list is drawn in the column at the left, whichever side it is (the git host finds the
//!   column's panel there, `Browser::git_side`). The display, the tree, where the keyboard was in
//!   git and `git_wide` are kept and come back as they were (E40).
//! - **Keys**: while the editor has the keyboard, each pass's inputs go to
//!   [`EditView::press`] in their order until [`EditView::asking`], each one given taken out of
//!   the pass (ED-dialogs' contract); then [`EditView::dialogs_ui`] reads the rest. F9 then 1, 2
//!   or 3 leaves for that view (§6.4); the shell's hook makes no F2 or F5 of a digit meanwhile
//!   (E5, `gui::set_editor_keys`). The column's keys are the list's or the git panel's but for
//!   §6.3's rows ([`Browser::column_keys`], [`Browser::git_column_keys`]).
//! - **Saving** is `edit::file::Session`'s, on a worker ([`job`], ED-progress): Save, Overwrite
//!   and Save copy, with Reload and the read again of Ctrl/⌘+R, run there with their progress
//!   on the status row and Esc to stop them where nothing has changed yet; no edit is made
//!   meanwhile (E24) and every exit waits for them. They go over the editor's `Origin` (E14): on
//!   a remote a session of its own, connected at its first use (the first Save, Save copy or
//!   Reload — [`read_remote`], over it; the connect is the worker's too) and closed when the
//!   editor goes, so the window's channels stay 06 §6's. A Save that landed sends `FilesChanged`
//!   for the file's folder (§9.3): the column re-lists, the git panel soft-refreshes, and the
//!   preview is made again once the editor has closed.
//! - **sopen's own changes** (§9.4, E30): `FilesChanged` for the file's folder, `WorkTreeChanged`
//!   over it, or a listing of it makes the editor stat the file itself by its real path — here at
//!   once, on a remote on a worker over the browser's listing connection — and act once a change
//!   when it differs from the baseline: a clean local editor reads the file again on a worker
//!   ([`read_again`]), a clean remote one says Ctrl+R reads it, one with unsaved edits says Save
//!   will ask; a file gone keeps the buffer and says so.
//! - **Every exit** goes through [`EditView::leave`] (§6.4, §9.6): with unsaved edits the close
//!   prompt asks, on Cancel; what it chose comes back as `Chosen`. Ctrl/⌘+R's is no exit: the
//!   file is read again in place, so a read stopped or failed leaves the text as it was.
//! - **A journal an earlier session left** (§9.5, ED-recover) is listed on the read's worker,
//!   after the read, and offered over the editor as it opens — Restore · Later · Discard
//!   ([`recover`]); where the read failed but a journal is kept, the editor opens on nothing
//!   behind the row.
//! - **A new file** (ED-new, 12 §11): the command line's `edit=` start of a file that is not there
//!   yet (`State::edit_new`) whose read finds nothing, its folder a folder, opens on an empty
//!   buffer with a new file's session (`Session::new_file`), saying so; its first Save creates the
//!   file. §9.4's look finds nothing there the same, and the switch to another machine is refused
//!   until it is made.

mod job;
mod recover;

#[cfg(test)]
pub(crate) use job::Hold;

use super::*;
use crate::edit::arm::{Backend, Command as Act, Press};
use crate::edit::file::{self, Read, Saved, Session};
use crate::edit::ops::{Doubt, Editor, Said, Sel};
use crate::gui::cells::{Buffer, Cells, Pen};
use crate::gui::edit::{Chosen, EditView, Exit as Leaving, FileState};
use crate::gui::{save_as, Origin, Placeholder};
use crate::remote::{Stat, HASH_CHECK_MAX};
use crate::stream::{ReadError, ReaderKind};
use anyhow::{anyhow, Context as _};
use prepare::{SaveSlot, Stream};

/// The title row's cells kept before its clock for the mode button and the blank before it
/// (`chrome`'s `MODE_CELLS` + 1): the editor's menus and views stand where the browser's title
/// row has its place and views.
const MODE_RESERVE: u16 = 6;

/// Where the keyboard is while the editor is open (12 §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Text,
    Column,
}

/// Where F4 was pressed: where Esc or F3 goes back to (12 §6.2's last column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    List,
    Viewer,
    Git,
}

/// The editor open.
pub(crate) struct Editing {
    pub(crate) view: EditView,
    /// `None` once it closed or was discarded.
    pub(super) session: Option<Session>,
    /// The `Origin` its Saves go over (12 E14): on a remote a session connected at its first
    /// use, closed when the editor goes. `None` while a job has it ([`job`]).
    fs: Option<Origin>,
    /// What runs on the editor's worker (ED-progress): a Save, a read again, Restore or Discard.
    job: Option<job::Job>,
    /// The file as the browser names it — a link's own path; the read, the baseline and the
    /// Saves are the session's target, the file it names (12 §7.4).
    pub(crate) abs: String,
    pub(crate) name: String,
    pub(crate) layout: view::Editing,
    pub(crate) focus: Focus,
    from: From,
    git_wide_was: bool,
    /// The keyboard was in a git panel at F4 — under a viewer it opened too (E40).
    pub(super) git_focus_was: bool,
    /// The tree open at F4 (02 §3.1 O4): put away while the editor is open, back as it closes.
    pub(super) tree_was: Option<TreeSide>,
    /// What the sides showed at F4: shown again as the editor closes, so `git_wide`'s panel
    /// has the keyboard back in that pass (E40).
    shown_was: Option<[view::Content; 2]>,
    pub(super) backend: Backend,
    /// The grid's size the last pass: a change is a resize (E31).
    size: Option<(u16, u16)>,
    /// When the journal was last told, and the document's version then; whether it said
    /// `keeping…`.
    kept: Option<(f64, u64)>,
    pub(super) keeping: bool,
    /// A Save landed in this session (§9.3: the views made again).
    saved: bool,
    /// F9 waits for a view key (§6.4).
    views_armed: bool,
    save_as: Option<save_as::SaveAs>,
    /// `SOPEN_STATE` `exit=editor` (E33): xtools ends when this editor closes for where F4 was.
    exit_with: bool,
    /// The file as read (a link followed): its repository is looked up by it
    /// ([`Browser::editor_repo`]).
    path: String,
    /// The opening's encoding was guessed (08 §7.2): the switch's state carries it (v4).
    guessed: bool,
    /// §9.4's remote stat on its way (on the browser's listing connection, a worker) with the
    /// baseline it is to be compared with, and whether another event asked for a look meanwhile.
    pub(super) looking: Option<(Receiver<Result<Option<Stat>>>, file::Baseline)>,
    look_again: bool,
    /// The change §9.4 last acted on: not acted on again (`None` inside: the file was gone).
    seen: Option<Seen>,
    /// The journals an earlier session left, while the recovery row asks about them (§9.5).
    recovery: Option<recover::Recovering>,
}

/// A file's stat as §9.4 compares it: size, time, and here device and inode; `None`, gone.
type Seen = Option<(u64, std::time::SystemTime, Option<(u64, u64)>)>;

impl Editing {
    /// Nothing of the editor's is on its way — no look, no job (ED-progress): the window has
    /// settled, so a played key waits for a Save rather than land in it.
    pub(super) fn quiet(&self) -> bool {
        self.looking.is_none() && self.job.is_none()
    }
}

/// What the browser holds for the editor besides it (12 §6.2, §15): the read on its way, F4
/// waiting for a viewer's prompt, the receipt hooks, the next F4 for VS Code / Zed, the encoding
/// the next read takes, the viewer kept behind.
#[derive(Default)]
pub(crate) struct Around {
    /// The editor's whole read on its way (12 §7.4).
    pub(super) reading: Option<Reading>,
    /// F4 in a viewer whose prompt is up: the editor opens on this file, at this place, once the
    /// viewer has closed.
    pub(super) after: Option<(String, String, Option<u64>)>,
    /// `SOPEN_STATE` `edit=NAME`, `tab=git`, `exit=editor`, `close=ask` (12 §15): closing is
    /// asked for once the editor is on screen.
    pub(super) first: Option<String>,
    pub(super) tab_git: bool,
    pub(super) exit: bool,
    /// The command line's new file (ED-new, `State::edit_new`): the `edit=` start's entry is not
    /// there yet.
    pub(super) new: bool,
    /// The start's editor closed (E33): xtools ends — a close asked for at each pass until it
    /// does, so a window the switch opened (10 §7.2), which a close only returns from, ends the
    /// terminal's run too.
    pub(super) ending: bool,
    pub(super) close_ask: bool,
    /// The next F4 an editor key asks for goes to VS Code / Zed (Shift+F4, 12 E3).
    pub(super) external: bool,
    /// The encoding the editor's next read takes (E12: the viewer's on screen at F4, a given
    /// state's); `None`: the default pick (08 §7.2).
    pub(super) enc: Option<crate::encoding::Encoding>,
    /// The viewer of a revision or a diff F4 was pressed in (12 §6.2): kept as it is while the
    /// editor has the working file, and back on Esc or F3.
    pub(super) behind: Option<Viewer>,
    /// The tests' hold on the editor's jobs: each worker, its operation done, waits while it is
    /// set before it sends what it came to ([`job`]).
    #[cfg(test)]
    pub(super) hold_results: Option<Arc<job::Hold>>,
}

/// A whole read on its way (12 §7.4).
pub(crate) struct Reading {
    /// The file as the browser names it (its folder as the panel lists it; the read follows any
    /// link to the real file, which the save session keeps).
    abs: String,
    name: String,
    from: From,
    /// The read's result, and the journals of the file listed after it (§9.5).
    rx: Receiver<(Result<Opened, String>, recover::Listed)>,
    pub(super) cancel: Arc<AtomicBool>,
    /// The caret's byte once it opens.
    place: Option<u64>,
    /// What the switch's state gave of it (10 §7.4, v4).
    given: Option<switch_state::EditorState>,
    /// The Enter viewer F4 was pressed in, kept until the editor opens: back if nothing does.
    pub(super) parked: Option<Viewer>,
    /// `exit=editor` (12 E33): the editor this read opens ends xtools as it closes — the one an
    /// `edit=` start opens; nothing else does, nor a later one when this read fails or goes.
    pub(super) exit: bool,
    /// The `edit=` start of a new file (ED-new): this read finding nothing at its path, in a
    /// folder that is one, opens an empty buffer on a new file's session.
    new: bool,
    /// The worker has sent its result (the tests wait on it with no pass between).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) done: Arc<AtomicBool>,
}

impl Reading {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

/// A whole read that landed: the editor's `Origin` with it.
struct Opened {
    read: Read,
    fs: Origin,
    guessed: bool,
}

/// What the editor opens on ([`Browser::open_editor`]).
enum Got {
    /// The file, read whole.
    Read(Box<Opened>),
    /// Nothing: the read failed (why), and a journal of the file is kept (§9.5).
    Unread(String),
    /// Nothing: the command line's new file is not there yet (ED-new).
    New,
}

/// Nothing is at `path` on this machine — not even a link — and its folder is a folder: where a
/// new file's read that failed opens the new file's editor (ED-new).
fn not_there(path: &str) -> bool {
    let gone = matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    let folder = crate::remote::split_parent(path).0;
    !path.is_empty() && gone && std::path::Path::new(folder).is_dir()
}

/// The line for a file that is not text (12 §6.2).
fn not_text(name: &str) -> String {
    format!(
        "{name} is not text — Enter opens its viewer (2 = Hex edits bytes), Shift+F4 opens VS \
         Code / Zed"
    )
}

/// The line for a text file over the limit (12 §6.2).
fn too_big(name: &str, size: u64) -> String {
    format!(
        "{name} is {}: the editor reads files of at most 256 MiB — Enter views it, Shift+F4 opens \
         VS Code / Zed",
        crate::human(size)
    )
}

/// One event of a pass as the editor's keys take it (`edit::arm`'s [`Press`]): a key pressed
/// (a repeat too), typed text and what an input method commits, the clipboard's events. `None`
/// for the rest — a release, the pointer, a composition still under way, a focus report (told
/// once a pass, [`Browser::editing_before`]).
pub(crate) fn press_of(e: &egui::Event) -> Option<Press> {
    use egui::Event as E;
    Some(match e {
        E::Key {
            key,
            physical_key,
            pressed: true,
            modifiers,
            ..
        } => Press::Key {
            key: *key,
            physical: *physical_key,
            modifiers: *modifiers,
        },
        E::Text(text) => Press::Text(text.clone()),
        E::Ime(egui::ImeEvent::Commit(text)) => Press::Text(text.clone()),
        E::Copy => Press::Copy,
        E::Cut => Press::Cut,
        E::Paste(text) => Press::Paste(text.clone()),
        _ => return None,
    })
}

/// The bytes of the document, for Save As's producer.
struct Document(Vec<u8>);

impl save_as::Producer for Document {
    fn fill(&mut self, part: &mut std::fs::File, ctl: &save_as::Ctl<'_>) -> Result<u64> {
        use std::io::Write as _;
        part.write_all(&self.0)?;
        ctl.progress(self.0.len() as u64);
        Ok(self.0.len() as u64)
    }
}

/// The line for an entry that is no regular file: a FIFO, a socket, a device (12 §6.2).
fn not_regular(name: &str) -> String {
    format!("{name} is not a regular file — there is nothing to edit")
}

/// Why a remote read's transfer stopped before its end ([`read_remote`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stopped {
    /// More came than the stat's size.
    Grew,
    /// Esc.
    Cancelled,
    /// The reader took no more (`read_stream` ended or refused).
    Gone,
}

/// The transfer's side of [`read_remote`]: each write a chunk for the reader — at most `left`
/// bytes in all, none once `cancel` is set.
struct Chunks<'a> {
    tx: mpsc::SyncSender<Vec<u8>>,
    left: u64,
    cancel: &'a AtomicBool,
    stopped: Option<Stopped>,
}

impl std::io::Write for Chunks<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let stopped = if self.cancel.load(Ordering::Relaxed) {
            Some(Stopped::Cancelled)
        } else if buf.len() as u64 > self.left {
            Some(Stopped::Grew)
        } else if self.tx.send(buf.to_vec()).is_err() {
            Some(Stopped::Gone)
        } else {
            None
        };
        if let Some(why) = stopped {
            self.stopped = Some(why);
            return Err(std::io::Error::other("the editor's read stopped"));
        }
        self.left -= buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The reader's side of [`read_remote`]: the chunks as they come; 50 ms with none is an
/// `Interrupted` read, on which `read_stream` looks at Esc and asks again.
struct Pull {
    rx: mpsc::Receiver<Vec<u8>>,
    chunk: Vec<u8>,
    at: usize,
}

impl std::io::Read for Pull {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.at == self.chunk.len() {
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(chunk) => (self.chunk, self.at) = (chunk, 0),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(std::io::ErrorKind::Interrupted.into())
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = out.len().min(self.chunk.len() - self.at);
        out[..n].copy_from_slice(&self.chunk[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// A remote file's bytes whole over a connection — Reload's read and Ctrl/⌘+R's, on the
/// editor's `Origin` (§9.2, §9.4; on the editor's worker, [`job`]) — `path` its real path and
/// `stat` its stat: the transfer here, `read_stream` on a thread of its own, `progress` told
/// `(done, total)`. The transfer takes at most the stat's size — a byte more is a file that grew,
/// refused — and stops at its next chunk once `cancel` is set; `read_stream` looks at `cancel` as
/// each chunk comes and every 50 ms while none does.
fn read_remote(
    fs: &mut dyn RemoteFs,
    (path, stat): (&str, Stat),
    encoding: crate::encoding::Encoding,
    progress: &(dyn Fn(u64, u64) + Sync),
    cancel: &AtomicBool,
) -> Result<Read> {
    let size = stat.size;
    let (tx, rx) = mpsc::sync_channel(4);
    let (read, sent, stopped) = std::thread::scope(|s| {
        let reader = s.spawn(move || {
            let mut pull = Pull {
                rx,
                chunk: Vec::new(),
                at: 0,
            };
            // Gone when it ends: the transfer's next write fails, nothing waits on it.
            let mut told = |done, total| progress(done, total);
            file::read_stream(&mut pull, path, stat, encoding, &mut told, cancel)
        });
        let mut out = Chunks {
            tx,
            left: size,
            cancel,
            stopped: None,
        };
        let sent = fs.read_to(path, &mut out, &mut |_| {});
        let stopped = out.stopped;
        // The transfer is over: the reader's next pull is the end.
        drop(out);
        let read = (reader.join()).unwrap_or_else(|_| Err(anyhow!("the read stopped")));
        (read, sent, stopped)
    });
    if cancel.load(Ordering::Relaxed) || stopped == Some(Stopped::Cancelled) {
        bail!(crate::remote::Cancelled);
    }
    match (stopped, sent) {
        (Some(Stopped::Grew), _) => {
            bail!("{path} grew past its {size} bytes while it was read; try again when it is quiet")
        }
        // The transfer's own failure, not the short read it left `read_stream`.
        (None, Err(e)) => Err(e),
        _ => read,
    }
}

/// The whole read's reader on a stream (12 §7.4, E14): a `Bulk` reader of the opening's
/// `Source`, read in order from the start — a block its cache holds served from there, the rest
/// fetched on the stream's channel at the cache's cold end — never past the handle's size, the
/// stat the stream reads at; `cancel` looked at between reads and while one waits. Why a read
/// gave no bytes is kept.
struct Bulk<'a> {
    reader: crate::stream::Reader,
    at: u64,
    cancel: &'a AtomicBool,
    failed: Option<ReadError>,
}

impl std::io::Read for Bulk<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        match self.reader.read_at(self.at, out, self.cancel) {
            Ok(n) => {
                self.at += n as u64;
                Ok(n)
            }
            Err(why) => {
                self.failed = Some(why.clone());
                Err(std::io::Error::other(why))
            }
        }
    }
}

/// Why a read of `path` on a stream gave no bytes, as the status row says it: a file that
/// changed under it (its fences, 06 §5) is refused as one that grew or shrank is.
fn stream_error(path: &str, why: ReadError) -> anyhow::Error {
    match why {
        ReadError::Cancelled => anyhow!(crate::remote::Cancelled),
        ReadError::Changed | ReadError::Reloaded => {
            anyhow!("{path} changed while it was read; try again when it is quiet")
        }
        ReadError::Failed(why) => {
            anyhow!(
                "cannot read {path}: {}",
                crate::stream::explain(&anyhow!(why))
            )
        }
        ReadError::Closed => anyhow!("cannot read {path}: its stream closed"),
    }
}

/// The head of `stream`'s file for the kind and the encoding (08 §7.2): from its cache where
/// the preview or the viewer read it.
fn stream_head(stream: &Stream, size: u64, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let mut head = vec![0u8; size.min(crate::kind::SNIFF_BYTES as u64) as usize];
    let mut reader = stream.source.reader(ReaderKind::Bulk);
    let n = (reader.read_at(0, &mut head, cancel)).map_err(|why| stream_error(&stream.abs, why))?;
    head.truncate(n);
    Ok(head)
}

/// `stream`'s file whole for the editor (12 §7.4, E14): `read_stream` over a [`Bulk`] reader of
/// its `Source`, the stat the version it reads opened at (`Stream::at_now`) the baseline's — taken
/// once the reader is made, so a reload between them makes the read refused, never the bytes of
/// one version under the stat of another. The stream serves no byte past that size, so the read
/// takes at most it, and `read_stream` refuses one over 256 MiB; a file that changed under the
/// read, or ends sooner, is refused. With that stat.
fn read_streamed(
    stream: &Stream,
    encoding: crate::encoding::Encoding,
    cancel: &AtomicBool,
) -> Result<(Read, Stat)> {
    let reader = stream.source.reader(ReaderKind::Bulk);
    let (path, at) = (stream.abs.as_str(), stream.at_now());
    let mut bulk = Bulk {
        reader,
        at: 0,
        cancel,
        failed: None,
    };
    let read = file::read_stream(&mut bulk, path, at, encoding, &mut |_, _| {}, cancel);
    if cancel.load(Ordering::Relaxed) {
        bail!(crate::remote::Cancelled);
    }
    match bulk.failed {
        Some(why) => Err(stream_error(path, why)),
        None => read.map(|read| (read, at)),
    }
}

/// How the whole read reaches a remote file (12 §7.4, E14).
struct Remote {
    connect: Connect,
    label: String,
    /// The browser's listing connection: where the link is followed again at F4, so a lent
    /// stream reads the file the link names now (§7.4), with no session more.
    conn: Arc<Mutex<Box<dyn RemoteFs + Send>>>,
    /// The stream of the preview on screen, or of the Enter viewer F4 was pressed in, reading the
    /// file as it is (`Live`): the read's, its cached blocks not fetched again (E15).
    stream: Option<Stream>,
    /// What a stream opened for the read wakes.
    wake: crate::stream::Waker,
    /// When F4 came (06 §11's `open`).
    began: std::time::Instant,
}

/// The file at `abs` opened as a stream for the whole read, as an opening opens one (06 §2):
/// on a connection of its own that follows the link to the file it names, stats it and sniffs
/// its head — refused before the stream opens for an entry that is no regular file, a size over
/// 256 MiB or a file that is not text (`kind_of`). With what the server can do (06 §2's
/// placeholder answers) and the head.
fn open_stream(
    r: &Remote,
    (abs, name): (&str, &str),
    kind_of: &dyn Fn(&[u8], u64) -> crate::kind::Kind,
) -> Result<(Stream, Placeholder, Vec<u8>), String> {
    let why = |e: anyhow::Error| crate::stream::explain(&e);
    let mut fs = (r.connect)().map_err(why)?;
    let real = fs.realpath(abs).map_err(why)?;
    let stat = fs.stat(&real).map_err(why)?;
    if !stat.is_file {
        return Err(not_regular(name));
    }
    if stat.size > HASH_CHECK_MAX {
        return Err(too_big(name, stat.size));
    }
    let head = (fs.read_head(&real, crate::kind::SNIFF_BYTES)).map_err(why)?;
    if kind_of(&head, stat.size) != crate::kind::Kind::Text {
        return Err(not_text(name));
    }
    let answers = Placeholder {
        can_replace: fs.can_replace(),
        can_link: fs.can_link(),
    };
    let opening = crate::stream::Opening {
        label: show(Some(&r.label), &real),
        began: r.began,
        sniff: head.len() as u64,
    };
    let dial = Some(r.connect.clone());
    let opened = crate::gui::streamed::open(fs, &real, opening, dial, r.wake.clone(), None)
        .map_err(|not| why(not.error))?;
    let stream = Stream {
        source: opened.source,
        abs: real,
        at: opened.at,
    };
    Ok((stream, answers, head))
}

/// The whole read of `abs` on a worker: the kind by `name` and the sniff, the encoding as the
/// viewer picks it (08 §7.2), refused for an entry that is no regular file, over 256 MiB and
/// for a file that is not text. On a remote (`remote`) it reads the opening's stream (E14): the
/// bytes, the baseline and the Saves are the file it reads — through a link, the one the link
/// names. The editor's `Origin` comes with it.
fn read_whole(
    remote: Option<Remote>,
    (abs, name): (&str, &str),
    shown: Option<crate::encoding::Encoding>,
    cancel: &AtomicBool,
) -> Result<Opened, String> {
    // The encoding on screen at F4 (E12): the viewer's, else the default (08 §7.2).
    let chosen = |pick: crate::encoding::Pick| match shown {
        Some(encoding) => crate::encoding::Pick {
            encoding,
            guessed: false,
        },
        None => pick,
    };
    let kind_of = |head: &[u8], size: u64| {
        crate::kind::classify(
            name,
            || head[..head.len().min(crate::kind::SNIFF_BYTES)].to_vec(),
            size,
        )
    };
    let why = |e: anyhow::Error| format!("{e:#}");
    let Some(mut remote) = remote else {
        use std::io::Read as _;
        let meta = std::fs::metadata(abs).map_err(|e| format!("cannot open {abs}: {e}"))?;
        // A FIFO's open would wait for a writer: nothing is opened that is not a file.
        if !meta.is_file() {
            return Err(not_regular(name));
        }
        if meta.len() > HASH_CHECK_MAX {
            return Err(too_big(name, meta.len()));
        }
        let mut head = vec![0u8; crate::kind::SNIFF_BYTES];
        let n = std::fs::File::open(abs)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| format!("cannot read {abs}: {e}"))?;
        head.truncate(n);
        if kind_of(&head, meta.len()) != crate::kind::Kind::Text {
            return Err(not_text(name));
        }
        let pick = chosen(crate::encoding::pick(&head, (n as u64) < meta.len()));
        let read = file::read_local(abs, pick.encoding, &mut |_, _| {}, cancel).map_err(why)?;
        let at = crate::remote::stat_of(&meta);
        let fs = Origin::new(
            Box::new(crate::remote::LocalFs::new()),
            None,
            None,
            read.path.clone(),
            at,
        );
        return Ok(Opened {
            read,
            fs,
            guessed: pick.guessed,
        });
    };
    // The preview's or the viewer's stream as it stands, its head from its cache; else one
    // opened here, which goes with the read. Either is refused over 256 MiB, and when it is not
    // text, before the whole read. A lent stream reads the file its link named when it opened:
    // lent only while the link still names that file (followed again here, on the listing
    // connection), so the bytes and the Saves are the file it names now (§7.4).
    let lent = remote.stream.take().filter(|stream| {
        let mut fs = remote.conn.lock().unwrap_or_else(|p| p.into_inner());
        fs.realpath(abs).is_ok_and(|real| real == stream.abs)
    });
    let (stream, answers, head) = match lent {
        Some(stream) => {
            let size = stream.at_now().size;
            if size > HASH_CHECK_MAX {
                return Err(too_big(name, size));
            }
            let head = stream_head(&stream, size, cancel).map_err(why)?;
            if kind_of(&head, size) != crate::kind::Kind::Text {
                return Err(not_text(name));
            }
            // Nothing asked of the server yet: the first Save asks (06 §2).
            (stream, Placeholder::YES, head)
        }
        None => open_stream(&remote, (abs, name), &kind_of)?,
    };
    let pick = chosen(crate::encoding::pick(
        &head,
        (head.len() as u64) < stream.source.size(),
    ));
    let (read, at) = read_streamed(&stream, pick.encoding, cancel).map_err(why)?;
    // The editor holds no stream: a preview's or a viewer's stays theirs, one opened here
    // closes now. Its Saves go over an `Origin` that connects at its first use (E14).
    drop(stream);
    let Remote { connect, label, .. } = remote;
    let (fs, reconnect) = SaveSlot::new(answers).origin_fs(connect);
    let fs = Origin::new(fs, Some(reconnect), Some(label), read.path.clone(), at);
    Ok(Opened {
        read,
        fs,
        guessed: pick.guessed,
    })
}

/// The edited file read again as it is now, on the editor's worker ([`job`]: §9.2's Reload,
/// Ctrl/⌘+R, §9.4's re-read): its real path `path`, here through `read_local` (`fs` `None`), on
/// a remote [`read_remote`] over the editor's `Origin`; refused once it is no regular file.
/// `progress` is told `(done, total)`; Esc (`cancel`) stops it between its chunks.
fn read_again(
    fs: Option<&mut dyn RemoteFs>,
    path: &str,
    encoding: crate::encoding::Encoding,
    progress: &(dyn Fn(u64, u64) + Sync),
    cancel: &AtomicBool,
) -> Result<Read> {
    let name = crate::remote::split_parent(path).1;
    let Some(fs) = fs else {
        if !std::fs::metadata(path)
            .with_context(|| format!("cannot open {path}"))?
            .is_file()
        {
            bail!(not_regular(name));
        }
        let mut told = |done, total| progress(done, total);
        return file::read_local(path, encoding, &mut told, cancel);
    };
    let stat = fs.stat(path)?;
    if !stat.is_file {
        bail!(not_regular(name));
    }
    read_remote(fs, (path, stat), encoding, progress, cancel)
}

impl Browser {
    /// F4 on a file (the list's, the viewer's, the git panel's file row, a file in the column):
    /// xtools's editor (12 §6.2). From a viewer it closes first (its own prompt when it holds
    /// edits, 08 D2), the editor at its place.
    pub(super) fn edit_here(&mut self, ctx: &egui::Context, abs: String) {
        let name = crate::remote::split_parent(&abs).1.to_string();
        // §6.2's refusals before anything closes: a viewer F4 was pressed in stays.
        if let Some(why) = self.edit_refused(&abs, &name) {
            self.status = Status::error(why);
            return;
        }
        if self.editing.is_some() {
            // A viewer over the editor (the Git tab's diff) closes first.
            if self.viewer.is_some() {
                self.leave(ctx, Exit::List);
                if self.viewer.is_some() {
                    return;
                }
            }
            self.editor_open_here(ctx, abs);
            return;
        }
        // A revision's or a diff's viewer (03 §6.2–§6.3): the editor on the working file, the
        // viewer kept as it is for Esc (12 §6.2).
        if self.viewer.as_ref().is_some_and(|v| v.views.read_only()) {
            let behind = self.viewer.take();
            if self.start_editor(ctx, abs, name, From::Viewer, None) {
                self.ed.behind = behind;
                self.after_viewer(ctx);
            } else {
                // Refused at once: the viewer stays as it was.
                self.viewer = behind;
            }
            return;
        }
        if let Some(viewer) = self.viewer.as_mut() {
            // Its place, its encoding (E12) and its stream are this file's only when it shows
            // this file (`SOPEN_STATE`'s `open=A;edit=B` edits B over A's viewer).
            let same = viewer.abs == abs;
            let place = viewer.embedded.window.byte_place().filter(|_| same);
            let enc = viewer.embedded.window.encoding().map(|(enc, _)| enc);
            self.ed.enc = enc.filter(|_| same);
            self.exit = Exit::List;
            if !viewer.embedded.window.close_requested() {
                // Its prompt is up: the editor opens once it closes (`viewer_ui`).
                self.ed.after = Some((abs, name, place));
                return;
            }
            // The viewer's stream is the read's when it shows this file (12 E14): what it holds
            // is not read again.
            let lent = viewer.views.stream().filter(|_| same);
            // Kept until the editor opens: a read that fails or is cancelled gives it back.
            let parked = self.viewer.take();
            match self.start_editor_on(ctx, (abs, name), From::Viewer, place, lent) {
                true => {
                    self.after_viewer(ctx);
                    if let Some(r) = self.ed.reading.as_mut() {
                        r.parked = parked;
                    }
                }
                false => self.viewer = parked,
            }
            return;
        }
        let from = match self.git_focused() {
            Some(_) => From::Git,
            None => From::List,
        };
        let place = self.open_at.take();
        self.start_editor(ctx, abs, name, from, place);
    }

    /// A file asked for while the editor is open — F4, F3 or Enter on a file in the column, the
    /// Git tab's working file (Shift+F3), F4 in a viewer over the editor (12 §6.3): the edited
    /// file itself gives the editor the keyboard; another leaves for it through the close
    /// prompt.
    pub(super) fn editor_open_here(&mut self, ctx: &egui::Context, abs: String) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let target = e.session.as_ref().map(|s| s.target());
        if e.abs == abs || target == Some(abs.as_str()) {
            e.focus = Focus::Text;
            e.view.set_focused(true);
            self.git.focus = false;
            return;
        }
        self.editor_leave(ctx, Leaving::Open(abs));
    }

    /// The whole read for the editor, on a worker, after §6.2's refusals from what is known now:
    /// the name's kind and the listing's size — nothing is read for either.
    /// Whether a read started: refused at once, nothing did. A read still on its way is
    /// cancelled and goes, with the viewer it kept.
    pub(super) fn start_editor(
        &mut self,
        ctx: &egui::Context,
        abs: String,
        name: String,
        from: From,
        place: Option<u64>,
    ) -> bool {
        self.start_editor_on(ctx, (abs, name), from, place, None)
    }

    /// [`Browser::start_editor`], the read lent `lent` — the stream of the Enter viewer of this
    /// file F4 was pressed in (12 E14) — else the preview's ([`Browser::opening_stream`]).
    fn start_editor_on(
        &mut self,
        ctx: &egui::Context,
        (abs, name): (String, String),
        from: From,
        place: Option<u64>,
        lent: Option<Stream>,
    ) -> bool {
        if let Some(why) = self.edit_refused(&abs, &name) {
            self.status = Status::error(why);
            return false;
        }
        if let Some(old) = self.ed.reading.take() {
            old.cancel.store(true, Ordering::Relaxed);
            for left in [old.parked, self.ed.behind.take()].into_iter().flatten() {
                let on_screen = self.viewer.replace(left);
                self.drop_viewer();
                self.viewer = on_screen;
            }
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let remote = self.label.clone().map(|label| Remote {
            connect: self.connect.clone(),
            label,
            conn: self.conn.clone(),
            stream: self.opening_stream(lent, &abs),
            wake: {
                let waker = ctx.clone();
                Arc::new(move || waker.request_repaint())
            },
            began: std::time::Instant::now(),
        });
        // The journals' listing after the read (§9.5): its host label and cache.
        let around = (self.label.clone(), self.cache.clone());
        let shown = self.ed.enc.take();
        let (path, file, stop, waker) = (abs.clone(), name.clone(), cancel.clone(), ctx.clone());
        let sent = done.clone();
        std::thread::spawn(move || {
            let read = read_whole(remote, (&path, &file), shown, &stop);
            let listed = recover::list(&read, &path, &around, &stop);
            let _ = tx.send((read, listed));
            sent.store(true, Ordering::Relaxed);
            waker.request_repaint();
        });
        self.status = Status::info(format!("reading {name} for the editor…"));
        self.ed.reading = Some(Reading {
            abs,
            name,
            from,
            rx,
            cancel,
            place,
            given: None,
            parked: None,
            exit: false,
            new: false,
            done,
        });
        true
    }

    /// An `edit=` start ([`Browser::edit_here`] on `SOPEN_STATE`'s entry, 12 §15): `exit=editor`
    /// goes with the read it started (12 E33), and with nothing when it started none — refused
    /// at once — so no editor opened later ends xtools. So does the command line's new file
    /// (ED-new): only this read opens an empty buffer where it finds nothing.
    pub(super) fn edit_start(&mut self, ctx: &egui::Context, abs: String) {
        self.edit_here(ctx, abs);
        let exit = std::mem::take(&mut self.ed.exit);
        let new = std::mem::take(&mut self.ed.new);
        if let Some(reading) = self.ed.reading.as_mut() {
            (reading.exit, reading.new) = (exit, new);
        }
    }

    /// The opening's stream for a read of `abs` (12 E14, E15): `lent`, the Enter viewer's of
    /// this file, else the preview's of it on screen — lent, never taken, so a read that fails or
    /// is cancelled leaves it as it was — when it reads the file as it is (`Live`); a stream that
    /// changed, failed or names another file now is not read: the read opens its own.
    fn opening_stream(&self, lent: Option<Stream>, abs: &str) -> Option<Stream> {
        let live = |s: &Stream| s.source.state() == crate::stream::State::Live;
        lent.filter(live)
            .or_else(|| self.preview.stream(abs).filter(live))
    }

    /// §6.2's refusals from what is known now, nothing read: a name whose kind is not text, an
    /// entry the listing says is no regular file, a size over 256 MiB as the listing has it.
    fn edit_refused(&self, abs: &str, name: &str) -> Option<String> {
        if crate::kind::by_extension(name).is_some_and(|k| k != crate::kind::Kind::Text) {
            return Some(not_text(name));
        }
        // The viewer on the file knows its kind: a binary's first view is Hex (08 §3).
        let viewed = (self.viewer.as_ref())
            .filter(|v| v.abs == abs)
            .and_then(|v| v.views.set.slot(crate::views::Slot::One));
        if viewed.is_some_and(|v| !matches!(v, crate::views::View::Text | crate::views::View::Page))
        {
            return Some(not_text(name));
        }
        let folder = crate::remote::split_parent(abs).0;
        let listed = self.panels.iter().find_map(|p| {
            (p.dir == folder)
                .then(|| p.entries.iter().find(|e| e.name == name))
                .flatten()
        });
        match listed {
            Some(e) if e.kind == EntryKind::Special => Some(not_regular(name)),
            Some(e) if e.size > HASH_CHECK_MAX => Some(too_big(name, e.size)),
            _ => None,
        }
    }

    /// The whole read's news: the editor opens — on nothing where the read failed but a journal
    /// of the file is kept, its recovery row up (§9.5), or on a new file's empty buffer where the
    /// command line's new file is still not there (ED-new) — or the status row says why not.
    pub(super) fn poll_reading(&mut self, ctx: &egui::Context) {
        let Some(reading) = self.ed.reading.as_ref() else {
            return;
        };
        let (result, listed) = match reading.rx.try_recv() {
            Ok(got) => got,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => (
                Err("the read stopped without a result".into()),
                recover::Listed::default(),
            ),
        };
        let reading = self.ed.reading.take().expect("polled");
        let new = reading.new && self.label.is_none() && not_there(listed.target());
        match result {
            Ok(opened) => self.open_editor(ctx, reading, Got::Read(Box::new(opened)), listed),
            Err(_) if new => self.open_editor(ctx, reading, Got::New, listed),
            Err(why) if listed.offers() => self.open_editor(ctx, reading, Got::Unread(why), listed),
            Err(why) => self.reading_ended(reading, Status::error(listed.unoffered(why))),
        }
    }

    /// Esc while the read is on its way: nothing opens, at once — the read stops at its next
    /// chunk, its result goes nowhere.
    pub(super) fn reading_cancel(&mut self) {
        if let Some(reading) = self.ed.reading.take() {
            reading.cancel.store(true, Ordering::Relaxed);
            let line = format!("cancelled; {} was not opened", reading.name);
            self.reading_ended(reading, Status::info(line));
        }
    }

    /// Nothing opened (the read failed, or Esc): the viewer F4 was pressed in is back — the
    /// Enter viewer it closed, or the revision's kept behind (12 §6.2) — and the status row
    /// says why.
    fn reading_ended(&mut self, reading: Reading, line: Status) {
        if let Some(back) = reading.parked.or_else(|| self.ed.behind.take()) {
            let on_screen = self.viewer.replace(back);
            if on_screen.is_some() {
                // Another one came meanwhile: it stays, the one F4 left goes.
                self.drop_viewer();
                self.viewer = on_screen;
            }
        }
        self.status = line;
    }

    /// The editor on the file just read, with the keyboard; the active list in the column. The
    /// journals of the file `listed` found are offered over it (§9.5) — and where the read failed
    /// (`Unread`, a journal being kept) it opens on nothing, with no session, behind their row.
    /// A new file (`New`, ED-new) opens on nothing too, but with a new file's session, saying so:
    /// its journals' row is offered over it as over a file read, Later and Discard leaving it.
    fn open_editor(
        &mut self,
        ctx: &egui::Context,
        mut reading: Reading,
        got: Got,
        listed: recover::Listed,
    ) {
        let new = matches!(got, Got::New);
        let (read, fs, guessed, unread) = match got {
            Got::Read(opened) => {
                let Opened { read, fs, guessed } = *opened;
                (Some(read), fs, guessed, None)
            }
            // Nothing read: an `Origin` of its own for Restore's checks and the Saves after it —
            // here the local disk; on a remote one that connects at its first use (E14).
            Got::Unread(why) => {
                let fs = recover::unread_origin(self.connect.clone(), self.label.clone(), &listed);
                (None, fs, false, Some(why))
            }
            Got::New => {
                let fs = recover::unread_origin(self.connect.clone(), self.label.clone(), &listed);
                (None, fs, false, None)
            }
        };
        // A given state's encoding is its own, guessed or not as it says (v4).
        let guessed = (reading.given.as_ref())
            .filter(|g| g.encoding.is_some())
            .map_or(guessed, |g| g.guessed);
        // The Enter viewer F4 was pressed in goes now that the editor opens — but over nothing
        // read it waits behind the row, as a revision's viewer does, for Later or Discard to
        // give it back as a failed read does (ED-recover).
        let parked = reading.parked.take();
        let kept_behind = unread.is_some() && parked.is_some() && self.ed.behind.is_none();
        match parked {
            Some(parked) if kept_behind => self.ed.behind = Some(parked),
            Some(parked) => {
                let on_screen = self.viewer.replace(parked);
                self.drop_viewer();
                self.viewer = on_screen;
            }
            None => {}
        }
        // Nothing read (the file is gone): nothing behind the recovery row.
        let original = read.as_ref().map_or_else(
            || crate::edit::buffer::Original::new(Vec::new(), crate::encoding::Encoding::Utf8),
            |read| read.original.clone(),
        );
        let doubt = Doubt::of(&original, guessed);
        let mut ed = Editor::open(original, doubt);
        let given = reading.given.clone();
        let place = given.as_ref().map(|g| g.caret).or(reading.place);
        if let Some(at) = place {
            ed.place(at.min(ed.buffer().len()), false);
        }
        if let Some(g) = &given {
            if g.ovr {
                ed.toggle_insert();
            }
            // The range and its kind (12 E41): `place` could only make a selection.
            if let Some(block) = g.block() {
                ed.set_sel(Sel {
                    caret: ed.caret(),
                    block: Some(block),
                });
            }
        }
        let backend = match crate::gui::in_terminal(ctx) {
            true => Backend::Terminal,
            false => Backend::Window,
        };
        let name = reading.name.clone();
        let mut view = EditView::new(ed, &name, backend, guessed);
        if let Some(top) = given.as_ref().map(|g| g.top) {
            view.set_top(top);
        }
        if let Some(line) = view.editor().opening_line(&name) {
            view.say(Said::Warned(line));
        }
        let session = match (read.as_ref(), new) {
            (Some(read), _) => Some(Session::new(
                read,
                self.label.as_deref(),
                &self.cache,
                crate::journal::disk(),
            )),
            // A mistyped path is seen at once (ED-new).
            (None, true) => {
                view.say(Said::Warned(file::new_line(&name)));
                let disk = crate::journal::disk();
                Some(Session::new_file(listed.target(), &self.cache, disk))
            }
            (None, false) => None,
        };
        let path = read.map_or_else(|| listed.target().to_string(), |read| read.path);
        view.set_file(FileState {
            shown: show(self.label.as_deref(), &path),
            can_replace: fs.can_replace(),
            journal: None,
            running: false,
        });
        let repo = self.editor_repo(&path);
        let tab = match (given.as_ref(), reading.from) {
            (Some(g), _) => g.tab,
            (None, From::Git) => view::Tab::Git,
            _ if std::mem::take(&mut self.ed.tab_git) => view::Tab::Git,
            _ => view::Tab::Dir,
        };
        let layout = view::Editing {
            tab,
            column: given.as_ref().is_none_or(|g| g.column),
            wide: given.as_ref().is_some_and(|g| g.wide),
            repo,
        };
        let focus = match given.as_ref().map(|g| g.focus) {
            Some(switch_state::EditorFocus::Column) => Focus::Column,
            _ => Focus::Text,
        };
        let git_wide_was = std::mem::take(&mut self.git.wide);
        let git_focus_was = self.git.focus;
        self.git.focus = focus == Focus::Column && tab == view::Tab::Git;
        // The tree is put away with its snapshot (it would have the keys before the editor,
        // `ui`), and comes back as the editor closes.
        view.set_focused(focus == Focus::Text);
        self.status = Status::default();
        // The pass the read lands in: its keys were pressed at the list's screen, and the shell's
        // hook made F-keys of their digits with no editor to say otherwise (E5) — none is the
        // editor's. From the next pass on the hook knows it has the keyboard.
        drop_keys(ctx);
        crate::gui::set_editor_keys(ctx, focus == Focus::Text);
        self.editing = Some(Box::new(Editing {
            view,
            session,
            fs: Some(fs),
            job: None,
            abs: reading.abs.clone(),
            name,
            layout,
            focus,
            from: reading.from,
            git_wide_was,
            git_focus_was,
            tree_was: self.tree.take(),
            shown_was: self.shown.clone(),
            backend,
            size: None,
            kept: None,
            keeping: false,
            saved: false,
            views_armed: false,
            save_as: None,
            exit_with: reading.exit,
            path,
            guessed,
            looking: None,
            look_again: false,
            seen: None,
            recovery: None,
        }));
        self.moved_at = None;
        self.recovery_offer(listed, unread, kept_behind);
    }

    /// The Git tab's repository for the file at `path` (12 §6.2, E40): a pinned panel's, when the
    /// file is in it; else the one detection found for the file's folder, or for the active
    /// list's, when the file is in it.
    fn editor_repo(&self, path: &str) -> Option<String> {
        let folder = crate::remote::split_parent(path).0;
        let inside = |top: &str| path.starts_with(&format!("{}/", top.trim_end_matches('/')));
        (self.git.pin.as_ref())
            .map(|p| p.repo.clone())
            .filter(|top| inside(top))
            .or_else(|| self.git.repo_of(folder).map(str::to_string))
            .or_else(|| {
                self.git
                    .repo_of(&self.panels[self.active].dir)
                    .map(str::to_string)
            })
            .filter(|top| inside(top))
    }

    /// A folder's git detection answered (03 §2) while the editor is open with no repository —
    /// an `edit=` start opens the editor before its folder's detection has answered (12 §11):
    /// the Git tab's repository is looked up again, as F4 would have found it then. The column
    /// already on its Git tab with the keyboard gets the panel's keys, as Tab gives them (§6.3).
    pub(super) fn editor_repo_again(&mut self) {
        let Some(path) = (self.editing.as_ref())
            .filter(|e| e.layout.repo.is_none())
            .map(|e| e.path.clone())
        else {
            return;
        };
        let repo = self.editor_repo(&path);
        if let Some(e) = self.editing.as_mut() {
            e.layout.repo = repo;
            let column_git = e.focus == Focus::Column && e.layout.tab == view::Tab::Git;
            if e.layout.repo.is_some() && column_git {
                self.git.focus = true;
                self.moved_at = None;
            }
        }
    }

    /// The editor goes: the journal with nothing unsaved (§9.5), and the display, the tree, the
    /// git panel's keyboard and `git_wide` as they were — what any way out does first.
    pub(super) fn drop_editor(&mut self) -> Option<Box<Editing>> {
        let mut e = self.editing.take()?;
        if let Some(session) = e.session.take() {
            session.close(e.view.editor());
        }
        self.shown = e.shown_was.take();
        self.tree = e.tree_was.take();
        self.git.wide = e.git_wide_was;
        self.git.focus = e.git_focus_was;
        self.moved_at = None;
        Some(e)
    }

    /// The editor goes, for `exit` (§6.4): [`Browser::drop_editor`], then the exit is taken.
    pub(super) fn close_editor(&mut self, ctx: &egui::Context, exit: Leaving) {
        let Some(e) = self.drop_editor() else {
            return;
        };
        let Editing {
            view,
            fs,
            abs,
            name,
            from,
            saved,
            exit_with,
            ..
        } = *e;
        // Its `Origin`'s session is let go now (E14), before any exit opens another. It closes on
        // a thread of its own (`SaveSlot`: an SFTP close waits for its reply), so a read again
        // (Ctrl+R) or of another file may connect while that close is still on its way.
        drop(fs);
        let caret = view.editor().caret();
        let b = view.editor().buffer();
        let line_start = b.line_start(b.line_of(caret)).unwrap_or(0);
        crate::gui::set_editor_keys(ctx, false);
        if saved {
            // §9.3: the preview is made again over the saved file.
            self.preview.refresh(&abs);
        }
        self.status = Status::default();
        let view_it = |b: &mut Browser, at: u64, view: Option<u8>| {
            b.open_at = Some(at);
            b.open_view = view;
            b.start_open(ctx, abs.clone(), name.clone());
        };
        // The revision's viewer F4 came from: back as it was on Esc and F3, else it goes.
        if let Some(behind) = self.ed.behind.take() {
            let back = matches!(exit, Leaving::Leave) && self.viewer.is_none();
            if !back {
                self.viewer = Some(behind);
                self.drop_viewer();
            } else {
                self.viewer = Some(behind);
                ctx.memory_mut(|m| m.surrender_focus(list_id()));
                return;
            }
        }
        match exit {
            Leaving::Leave if from == From::Viewer => view_it(self, line_start, None),
            Leaving::Leave if exit_with => {
                self.ed.ending = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Leaving::Leave | Leaving::Switch => {}
            Leaving::View => view_it(self, line_start, None),
            Leaving::Views(n) => view_it(self, line_start, Some(n)),
            Leaving::External => self.launch_external(ctx, abs, false),
            Leaving::Open(path) => {
                let name = crate::remote::split_parent(&path).1.to_string();
                match crate::kind::by_extension(&name) {
                    Some(k) if k != crate::kind::Kind::Text => self.start_open(ctx, path, name),
                    _ => {
                        self.start_editor(ctx, path, name, From::List, None);
                    }
                }
            }
            Leaving::Reread => {
                self.start_editor(ctx, abs, name, from, Some(caret));
            }
            Leaving::Close => crate::gui::request_close(ctx),
        }
    }

    /// An exit of §6.4 asked for: taken at once with nothing unsaved, else the close prompt.
    pub(super) fn editor_leave(&mut self, ctx: &egui::Context, exit: Leaving) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if e.view.leave(exit.clone()) {
            self.editor_go(ctx, exit);
        }
    }

    /// An exit nothing holds any more, taken: the editor goes — but for Ctrl/⌘+R, which reads
    /// the file again in place, on the editor's worker ([`job`]), so a read that is stopped or
    /// fails leaves the text as it was (§9.4, ED-progress). An editor with no session (nothing
    /// was read) reads it as F4 does.
    fn editor_go(&mut self, ctx: &egui::Context, exit: Leaving) {
        match exit {
            Leaving::Reread if self.editing_has_session() => {
                self.editor_read_again(ctx, job::Again::Reread)
            }
            exit => self.close_editor(ctx, exit),
        }
    }

    /// The editor holds a session: it read its file, or Restore rebuilt one.
    fn editing_has_session(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| e.session.is_some())
    }

    /// The pass's part of the editor before its keys: Esc on a read on its way, the backend it
    /// is in now, a resize and a focus report told, the journal told, the keyboard where a
    /// click or the git panel's dialog put it.
    pub(super) fn editing_before(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        // E33: the start's editor closed in a window the switch opened, which the close only
        // returned from — this backend's run ends too.
        if self.ed.ending {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Esc while the read is on its way, wherever F4 was pressed (a git panel's keys never
        // reach the list's Stop).
        let esc = |i: &mut egui::InputState| keys::take(i, Key::Escape, keys::Mods::None);
        if self.ed.reading.is_some() && ctx.input_mut(esc) {
            self.reading_cancel();
        }
        // `close=ask` (12 §15): once the editor is drawn and `SOPEN_KEYS` played, closing is
        // asked for — unsaved edits bring up the close prompt, its receipt.
        let shown = self.editing.as_ref().is_some_and(|e| e.view.ready());
        if self.ed.close_ask && shown && self.script.is_empty() && self.script_gap == 0 {
            self.ed.close_ask = false;
            self.editor_leave(ctx, Leaving::Close);
        }
        // The editor's job (ED-progress): what landed, and Esc on it.
        self.editor_job_pass(ctx);
        self.editor_look_landed(ctx);
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let backend = match crate::gui::in_terminal(ctx) {
            true => Backend::Terminal,
            false => Backend::Window,
        };
        if backend != e.backend {
            // The switch moved the editor in this process (EW-1): the keys are the new
            // backend's, and this pass's were read for the other one.
            e.backend = backend;
            e.view.set_backend(backend);
            drop_keys(ctx);
            crate::gui::set_editor_keys(ctx, e.focus == Focus::Text);
        }
        // E31: a resize and a focus report reach the keys every pass, wherever the keyboard is
        // and whatever asks — in a terminal Shift is not known after either.
        let grid = Grid::over(ctx.content_rect());
        let size = (grid.cols, grid.rows);
        let mut told = Vec::new();
        if e.size.replace(size).is_some_and(|was| was != size) {
            told.push(e.view.press(&Press::Resize));
        }
        let focused = |i: &egui::InputState| {
            (i.events.iter()).any(|e| matches!(e, egui::Event::WindowFocused(_)))
        };
        if ctx.input(focused) {
            told.push(e.view.press(&Press::Focus));
        }
        // A git panel's dialog takes the keyboard (X4-menu): the column's Git tab has it then.
        if self.git.focus && e.layout.tab == view::Tab::Git {
            e.focus = Focus::Column;
        }
        e.view.set_focused(e.focus == Focus::Text);
        // §9.5: the journal at most 250 ms after a change — any change: the view's version, one
        // more at each (a second Backspace of a run changes neither the steps nor the pieces'
        // count, nor what the add buffer holds).
        if let Some(session) = e.session.as_mut() {
            let doc = e.view.version();
            let due = match e.kept {
                // `keeping…` until `original` is durable: asked again until it says `kept`.
                Some((at, _)) if e.keeping => now - at >= 0.25,
                Some((_, was)) if was == doc => false,
                Some((at, _)) => now - at >= 0.25,
                None => !e.view.editor().buffer().is_saved(),
            };
            if due {
                let keep = session.keep(e.view.editor());
                e.keeping = keep == crate::journal::Keep::Keeping;
                e.view.set_keep(keep);
                e.kept = Some((now, doc));
            }
            if e.keeping || e.kept.is_some_and(|(_, was)| was != doc) {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        for command in told {
            self.editor_command(ctx, command);
        }
    }

    /// The editor's keys of the pass (the module's "Keys"), while it has the keyboard.
    pub(super) fn editor_keys(&mut self, ctx: &egui::Context) {
        // A file operation's question or report has the keyboard over the editor (04 §5.1).
        if self.ops.holds_keyboard() {
            return;
        }
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if e.save_as.is_some() {
            return;
        }
        let mut i = 0;
        loop {
            let Some(e) = self.editing.as_mut() else {
                return;
            };
            if e.focus != Focus::Text || e.view.asking() || e.save_as.is_some() {
                return;
            }
            let Some(event) = ctx.input(|inp| inp.events.get(i).cloned()) else {
                return;
            };
            // F9, then 1, 2 or 3: that view (§6.4); any other key ends the arming.
            if let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = &event
            {
                if e.views_armed {
                    // 1, 2 or 3 is that view; any other key — Esc too — ends the arming and
                    // goes, with its text (08 D4).
                    e.views_armed = false;
                    let n = match key {
                        Key::Num1 => Some(1),
                        Key::Num2 => Some(2),
                        Key::Num3 => Some(3),
                        _ => None,
                    };
                    ctx.input_mut(|inp| {
                        inp.events.remove(i);
                        if matches!(inp.events.get(i), Some(egui::Event::Text(_))) {
                            inp.events.remove(i);
                        }
                    });
                    if let Some(n) = n.filter(|_| modifiers.is_none()) {
                        self.editor_leave(ctx, Leaving::Views(n));
                    }
                    continue;
                } else if *key == Key::F9 && modifiers.is_none() {
                    e.views_armed = true;
                    ctx.input_mut(|inp| inp.events.remove(i));
                    continue;
                }
            }
            let Some(press) = press_of(&event) else {
                i += 1;
                continue;
            };
            ctx.input_mut(|inp| {
                // A committed composition ends the preedit the view draws (it reads the pass's
                // input method events after this): the commit itself is taken.
                if matches!(event, egui::Event::Ime(_)) {
                    inp.events[i] = egui::Event::Ime(egui::ImeEvent::Preedit {
                        text: String::new(),
                        active_range_chars: None,
                    });
                    i += 1;
                } else {
                    inp.events.remove(i);
                }
            });
            let command = e.view.press(&press);
            self.editor_command(ctx, command);
        }
    }

    /// What a key, a menu or a prompt asked of the binding (the editor made its edits itself).
    pub(super) fn editor_command(&mut self, ctx: &egui::Context, command: Act) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        // One job at a time: a Save, Save copy or Save As… asked for while one runs is not
        // started (its line says what runs; ED-progress) — nor while a dialog of the editor's
        // asks (the recovery row: a switch's Save waits for its answer).
        let busy = e.job.is_some() || e.view.asking();
        if busy && matches!(command, Act::Save | Act::SaveCopy | Act::SaveAs) {
            return;
        }
        match command {
            Act::Save => self.editor_save(ctx, false),
            Act::SaveCopy => self.editor_save_copy(ctx),
            Act::SaveAs => self.editor_save_as(),
            Act::Leave => self.editor_leave(ctx, Leaving::Leave),
            Act::View => self.editor_leave(ctx, Leaving::View),
            Act::External => self.editor_leave(ctx, Leaving::External),
            Act::Reread => self.editor_leave(ctx, Leaving::Reread),
            Act::Close => self.editor_leave(ctx, Leaving::Close),
            Act::Panel => {
                e.layout.column = true;
                e.focus = Focus::Column;
                e.view.set_focused(false);
                self.git.focus = e.layout.tab == view::Tab::Git && e.layout.repo.is_some();
                self.moved_at = None;
            }
            Act::Help => help::open(ctx, help::editor_page(e.backend == Backend::Terminal)),
            Act::Copy | Act::Cut => {
                if let Some(text) = e.view.clip_text() {
                    ctx.copy_text(text.to_string());
                }
            }
            // The window's paste: the clipboard's text comes as a `Paste` event.
            Act::PasteClipboard => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            _ => {}
        }
    }

    /// Save As… (07 §7): the modal, over the document's bytes.
    fn editor_save_as(&mut self) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let mut bytes = Vec::new();
        if e.view.editor().buffer().write_to(&mut bytes).is_err() {
            return;
        }
        let job = save_as::Job {
            name: e.name.clone(),
            size: save_as::Size::Exact(bytes.len() as u64),
            rate: None,
            producer: Box::new(Document(bytes)),
        };
        let chooser: Box<dyn crate::gui::binary::Chooser> =
            Box::new(crate::gui::binary::NativeChooser);
        e.save_as = Some(save_as::SaveAs::new(
            job,
            &crate::gui::binary::download_dir(),
            chooser,
        ));
    }

    /// `FilesChanged` for the edited file's folder (§9.3): the panels showing it re-list, a git
    /// panel over it soft-refreshes.
    fn editor_files_changed(&mut self, ctx: &egui::Context) {
        let Some(e) = self.editing.as_ref() else {
            return;
        };
        let dir = crate::remote::split_parent(&e.abs).0.to_string();
        let host = self.label.clone();
        self.event(
            ctx,
            BrowserEvent::FilesChanged {
                host,
                dirs: vec![dir],
            },
        );
    }

    /// After the editor's draw: what its dialogs chose, its menus' and prompts' commands, `[↕]`.
    pub(super) fn editing_after(&mut self, ctx: &egui::Context) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if let Some(modal) = e.save_as.as_mut() {
            if let Some(end) = modal.show(ctx) {
                match end {
                    save_as::Ended::Saved { line, .. } => e.view.elsewhere(line),
                    save_as::Ended::Closed => e.view.gave_up(),
                }
                e.save_as = None;
                // A job still runs (a read again began under the modal): no edit meanwhile.
                if e.job.is_some() {
                    e.view.set_running(true);
                }
                // A look asked for while the modal was up (§9.4).
                if e.job.is_none() && std::mem::take(&mut e.look_again) {
                    self.editor_look(ctx);
                }
            }
        }
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if e.view.take_column_click() {
            e.layout.column = !e.layout.column;
            if !e.layout.column {
                e.focus = Focus::Text;
                self.git.focus = false;
            }
            self.moved_at = None;
        }
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let commands = e.view.take_commands();
        let chosen = e.view.take_chosen();
        for command in commands {
            self.editor_command(ctx, command);
        }
        for choice in chosen {
            match choice {
                // Never while a job runs (its session may be on the worker, its read about to
                // land): the job's line says what runs, and the prompt can be answered after it.
                Chosen::Discard(_) if self.editing.as_ref().is_some_and(|e| e.job.is_some()) => {}
                Chosen::Go(exit) => self.editor_go(ctx, exit),
                // Ctrl/⌘+R's Discard: the edits go once the file read again lands — a read
                // stopped or failed leaves them, kept (§9.4, ED-progress).
                Chosen::Discard(Leaving::Reread) if self.editing_has_session() => {
                    self.editor_read_again(ctx, job::Again::Discarded)
                }
                Chosen::Discard(exit) => {
                    if let Some(session) = self.editing.as_mut().and_then(|e| e.session.take()) {
                        session.discard();
                    }
                    self.close_editor(ctx, exit);
                }
                Chosen::Reload => self.editor_read_again(ctx, job::Again::Reload),
                Chosen::Overwrite => self.editor_save(ctx, true),
                Chosen::Recover(answer) => self.recovery_answer(ctx, answer),
            }
        }
    }

    /// §9.4 (E30) where `dir` changed — a listing of it landed, `FilesChanged` named it, or a
    /// `WorkTreeChanged` covers it (`under`): the editor looks when its file is there.
    pub(super) fn editor_looks(&mut self, ctx: &egui::Context, dir: &str, under: bool) {
        let Some(e) = self.editing.as_ref() else {
            return;
        };
        let target = e.session.as_ref().map(|s| s.target().to_string());
        let inside = |file: &str| {
            let folder = crate::remote::split_parent(file).0;
            let top = dir.trim_end_matches('/');
            folder == dir || (under && (folder == top || folder.starts_with(&format!("{top}/"))))
        };
        if inside(&e.abs) || target.as_deref().is_some_and(inside) {
            self.editor_look(ctx);
        }
    }

    /// §9.4 (E30): the editor looks at its file — its stat now, by its real path. Here that is
    /// one `stat`; on a remote it runs on a worker over the browser's listing connection, so no
    /// event holds the frame on the network ([`Browser::editor_looked`] when it lands).
    fn editor_look(&mut self, ctx: &egui::Context) {
        let conn = self.conn.clone();
        let remote = self.label.is_some();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        // A job holds the session, or changes the file or the text: looked at once it ends.
        if e.job.is_some() {
            e.look_again = true;
            return;
        }
        let Some(session) = e.session.as_ref() else {
            return;
        };
        let target = session.target().to_string();
        if !remote {
            use std::os::unix::fs::MetadataExt as _;
            let now = match std::fs::metadata(&target) {
                Ok(m) => Some((crate::remote::stat_of(&m), Some((m.dev(), m.ino())))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return,
            };
            self.editor_looked(ctx, now);
            return;
        }
        if e.looking.is_some() {
            e.look_again = true;
            return;
        }
        let base = *session.baseline();
        let (tx, rx) = mpsc::channel();
        let waker = ctx.clone();
        std::thread::spawn(move || {
            let mut fs = conn.lock().unwrap_or_else(|p| p.into_inner());
            let _ = tx.send(fs.stat_opt(&target));
            waker.request_repaint();
        });
        e.looking = Some((rx, base));
    }

    /// The remote look's stat, once it has landed (each pass, `editing_before`). A Save that
    /// landed meanwhile moved the baseline it was asked against: it is dropped, and the file
    /// looked at again — the editor's own Save never warns.
    fn editor_look_landed(&mut self, ctx: &egui::Context) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let got = match e.looking.as_ref().map(|(rx, _)| rx.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(got)) => got,
            Some(Err(TryRecvError::Disconnected)) => Err(anyhow!("the look stopped")),
        };
        let asked = e.looking.take().map(|(_, base)| base);
        let moved = asked != e.session.as_ref().map(|s| *s.baseline());
        let again = std::mem::take(&mut e.look_again) || moved;
        // A stat that failed says nothing: the next event looks again.
        if let (Ok(stat), false) = (got, moved) {
            self.editor_looked(ctx, stat.map(|s| (s, None)));
        }
        if again {
            self.editor_look(ctx);
        }
    }

    /// What the look found (`now`: the stat and here the device and inode; `None`, gone), acted
    /// on only when it is not the baseline, once a change: a clean editor here reads the file
    /// again at its place, on the editor's worker; a clean remote one says Ctrl+R reads it again
    /// (the owner asks for a read over the network); one with unsaved edits says Save will ask; a
    /// file gone keeps the buffer and says so. A new file not there yet (ED-new) is as it was
    /// while nothing is there; one that appears is that change — `appeared on disk` with unsaved
    /// edits, a clean editor reading it, whose session is then that file's.
    fn editor_looked(&mut self, ctx: &egui::Context, now: Option<(Stat, Option<(u64, u64)>)>) {
        let remote = self.label.is_some();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let Some(session) = e.session.as_mut() else {
            return;
        };
        let base = *session.baseline();
        let absent = session.absent();
        let seen: Seen = now.as_ref().map(|(s, id)| (s.size, s.mtime, *id));
        let baseline = Some((base.size, base.mtime, base.id.map(|b| (b.dev, b.ino))));
        let id_known = base.id.is_some();
        // A new file not there yet (ED-new) is as it was exactly while nothing is there: any file
        // that is — one as empty and as dated as `Baseline::absent` too — appeared. Else, locally,
        // the device and inode count only when the baseline has them.
        let same = match (&seen, &baseline) {
            _ if absent => seen.is_none(),
            (Some((size, mtime, id)), Some((bs, bm, bid))) => {
                (size, mtime) == (bs, bm) && (!id_known || id == bid)
            }
            _ => false,
        };
        if same {
            e.seen = None;
            return;
        }
        if e.seen == Some(seen) {
            return;
        }
        e.seen = Some(seen);
        let name = e.name.clone();
        if now.is_none() {
            e.view.say(Said::Warned(format!(
                "{name} was deleted on disk — Save copy or F7 keeps your text"
            )));
            return;
        }
        if !e.view.editor().buffer().is_saved() {
            let what = match absent {
                true => "appeared on disk",
                false => "changed on disk",
            };
            e.view
                .say(Said::Warned(format!("{name} {what} — Save will ask")));
            return;
        }
        if remote {
            e.view.say(Said::Warned(format!(
                "{name} changed on disk — Ctrl+R reads it again"
            )));
            return;
        }
        // Under the recovery row the text is the one Restore replaces: not read again — the line
        // says so, and Ctrl/⌘+R reads it once the row is answered.
        if e.recovery.is_some() {
            e.view.say(Said::Warned(format!(
                "{name} changed on disk — Ctrl+R reads it again"
            )));
            return;
        }
        // Not under Save As…'s modal, which writes the text as it is: looked at again once it
        // has closed.
        if e.save_as.is_some() {
            e.seen = None;
            e.look_again = true;
            return;
        }
        // A clean local editor reads the file again at its place, on the editor's worker.
        self.editor_read_again(ctx, job::Again::Changed);
    }

    /// What the editor holds that a close or a switch would lose (07 §10): a job of its that
    /// writes running (a Save, Save copy, Restore or Discard — ED-progress) is a Save running.
    pub(super) fn editor_hold(&self) -> Option<crate::views::Hold> {
        let e = self.editing.as_ref()?;
        if e.job.as_ref().is_some_and(job::Job::writes) {
            return Some(crate::views::Hold::Saving);
        }
        Some(match e.view.editor().buffer().is_saved() {
            true => crate::views::Hold::Clean,
            false => crate::views::Hold::Unsaved,
        })
    }

    /// The editor's job that writes, while it runs: the window's job a switch waits for and a
    /// close would lose (10 §7.4; ED-progress).
    pub(super) fn editor_writing(&self) -> Option<String> {
        let e = self.editing.as_ref()?;
        let writes = e.job.as_ref().is_some_and(job::Job::writes);
        writes.then(|| format!("the save of {}", show(self.label.as_deref(), &e.abs)))
    }

    /// The switch to `to`, another machine, refused while the editor's file is not there yet
    /// (ED-new): its state carries the editor's path and the file is read there (10 §7.4), so a
    /// file never saved would arrive as nothing. One line, on the editor's status row and the
    /// browser's (the column's). Whether it refused.
    pub(super) fn editor_refuses_switch(&mut self, to: &str) -> bool {
        let Some(e) = self.editing.as_mut() else {
            return false;
        };
        if !e.session.as_ref().is_some_and(Session::absent) {
            return false;
        }
        let line = format!(
            "not switched to {to}: {} is not created yet — Save it first; the switch carries \
             saved files",
            e.name
        );
        e.view.say(Said::Refused(line.clone()));
        self.status = Status::error(line);
        true
    }

    /// The column's keys on its Dir tab (12 §6.3): the list's, but for its own rows.
    pub(super) fn column_keys(&mut self, ctx: &egui::Context) {
        while !self.ops.holds_keyboard() {
            let still = self
                .editing
                .as_ref()
                .is_some_and(|e| e.focus == Focus::Column && e.layout.tab == view::Tab::Dir);
            if !still {
                return;
            }
            let Some(command) = ctx.input_mut(|i| keys::lookup(i, Context::List)) else {
                return;
            };
            self.column_command(ctx, command);
        }
    }

    /// One of the Dir tab's keys (12 §6.3).
    pub(super) fn column_command(&mut self, ctx: &egui::Context, command: Command) {
        let panel = &self.panels[self.active];
        let entry = panel.current().cloned();
        let path = entry.as_ref().map(|e| panel.path_of(e));
        let edited = self.editing.as_ref().map(|e| e.abs.clone());
        let file = entry
            .as_ref()
            .filter(|e| matches!(e.kind, EntryKind::File | EntryKind::Unknown) && !e.lossy);
        let to_editor = |b: &mut Browser| {
            if let Some(e) = b.editing.as_mut() {
                e.focus = Focus::Text;
                e.view.set_focused(true);
            }
            b.git.focus = false;
        };
        match command {
            // F4, F3, Enter on a file: the edited one is the editor again; another is edited
            // here, or viewed, after the close prompt (any other file leaves for its viewer).
            Command::Edit | Command::View | Command::Open if file.is_some() => {
                if let Some(path) = path {
                    self.editor_open_here(ctx, path);
                }
            }
            // F4 on a folder: VS Code / Zed; Enter enters it.
            Command::Edit => match path {
                Some(path) if entry.as_ref().is_some_and(|e| e.name != panel::UP) => {
                    self.launch_external(ctx, path, true)
                }
                _ => {}
            },
            Command::External => {
                if let (Some(e), Some(path)) = (entry.as_ref(), path) {
                    self.launch_external(ctx, path, e.kind == EntryKind::Dir);
                }
            }
            Command::Open => self.run(ctx, command),
            Command::View => {}
            Command::Rename if path.is_some() && path == edited => {
                let name = self
                    .editing
                    .as_ref()
                    .map(|e| e.name.clone())
                    .unwrap_or_default();
                self.status = Status::error(format!(
                    "{name} is open in the editor — leave it to rename it"
                ));
            }
            // F6: the keyboard to the editor.
            Command::Move => to_editor(self),
            Command::OtherSide => {
                if let Some(e) = self.editing.as_mut() {
                    e.layout.tab = view::Tab::Git;
                    self.git.focus = e.layout.repo.is_some();
                    self.moved_at = None;
                }
            }
            Command::Stop if self.opening.is_some() || self.ops.busy() => self.stop(),
            Command::Stop => to_editor(self),
            Command::Pin => {
                self.status =
                    Status::info("pin the git panel from the browser — the Git tab is here");
            }
            // Empty here: Copy's target is not shown, the mode and the tree belong to the
            // layout underneath, there is no other panel.
            Command::Copy
            | Command::SwitchMode
            | Command::Tree
            | Command::SwapPanels
            | Command::SameFolder(_) => {}
            Command::Delete | Command::DeleteNow => {
                self.run(ctx, command);
                if let Some(e) = self.editing.as_ref() {
                    self.ops.hold_edited(&e.abs);
                }
            }
            other => self.run(ctx, other),
        }
    }

    /// The column's keys on its Git tab (12 §6.3): the git panel's, but for §6.3's own rows —
    /// taken in the pass's order, the panel given the keys before each.
    pub(super) fn git_column_keys(&mut self, ctx: &egui::Context) {
        use egui::Event as E;
        loop {
            let panel = self.git_focused();
            let dialog = panel.is_some_and(|i| self.git.panels[i].view.dialog_up());
            let mine = |e: &E| match e {
                E::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !dialog => {
                    let plain = modifiers.is_none();
                    let m = *modifiers;
                    (matches!(key, Key::F6 | Key::F9 | Key::Escape) && plain)
                        || (*key == Key::Tab && (plain || m.shift_only()))
                        || (*key == Key::G && keys::Mods::Command.matches(m))
                        || (*key == Key::G && keys::Mods::CommandShift.matches(m))
                }
                _ => false,
            };
            let at = ctx.input(|inp| inp.events.iter().position(mine));
            // Outside a work tree there is no panel: the tab's own keys only (12 §6.3).
            let keys = |b: &mut Browser| match panel {
                Some(_) => b.git_keys(ctx),
                None => drop_keys(ctx),
            };
            let Some(at) = at else {
                keys(self);
                return;
            };
            let rest = ctx.input_mut(|inp| inp.events.split_off(at));
            keys(self);
            let mut rest = rest.into_iter();
            let first = rest.next().expect("found");
            ctx.input_mut(|inp| inp.events.extend(rest));
            let E::Key { key, modifiers, .. } = first else {
                continue;
            };
            let Some(e) = self.editing.as_mut() else {
                return;
            };
            match key {
                Key::F6 | Key::Escape => {
                    e.focus = Focus::Text;
                    e.view.set_focused(true);
                    self.git.focus = false;
                }
                Key::Tab => {
                    e.layout.tab = view::Tab::Dir;
                    self.git.focus = false;
                }
                Key::G if modifiers.shift => {
                    e.layout.wide = !e.layout.wide;
                    self.moved_at = None;
                }
                Key::G => {
                    self.status =
                        Status::info("pin the git panel from the browser — the Git tab is here");
                }
                _ => {}
            }
            let still = self
                .editing
                .as_ref()
                .is_some_and(|e| e.focus == Focus::Column && e.layout.tab == view::Tab::Git);
            if !still {
                return;
            }
        }
    }

    /// The F-key row while the editor is open (12 §4, §6.3): the editor's while it has the
    /// keyboard; the list's or the git panel's while the column has it, slot 6 `Edit`, and the
    /// slots that are empty there.
    pub(super) fn editing_fkeys(&self) -> Vec<FKey> {
        let Some(e) = self.editing.as_ref() else {
            return Vec::new();
        };
        let edit = FKey {
            n: 6,
            label: "Edit",
        };
        let mut row = match (e.focus, e.layout.tab) {
            (Focus::Text, _) => return crate::gui::edit::KEYS.to_vec(),
            (Focus::Column, view::Tab::Dir) => keys::row(Context::List, self.mode),
            (Focus::Column, view::Tab::Git) => self
                .git_focused()
                .map_or_else(Vec::new, |i| self.git.panels[i].view.fkeys(self.mode)),
        };
        let empty: &[u8] = match e.layout.tab {
            view::Tab::Dir => &[5, 6, 9, 10],
            view::Tab::Git => &[6, 9],
        };
        row.retain(|k| !empty.contains(&k.n));
        row.push(edit);
        row.sort_by_key(|k| k.n);
        row
    }

    /// The screen while the editor is open (12 §4, §6): one grid from the title row to the status
    /// row — the title row's menus and views, the column with its tabs, the edit window, the
    /// status row, the editor's dialogs over all of it.
    pub(super) fn editing_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // A job's line, after the pass's keys: where it is replaces what a key just said.
        self.editor_job_line();
        let area = ui.max_rect();
        let grid = Grid::over(area);
        if grid.rows < 4 || grid.cols < 8 {
            return;
        }
        // The list keeps the keyboard: Tab, the arrows and Esc reach the keys as events, as in
        // `panels_ui`. Focusable, so egui keeps the focus there from pass to pass (a widget that
        // cannot take it loses it as it is made): every focus asked for again interrupts the
        // input method's composition (egui-winit turns the input method off and on), and a
        // Hangul commit then never arrives (12 E20). It senses no click: clicks stay the text's
        // and the column's.
        let git_modal = self
            .git_focused()
            .is_some_and(|i| self.git.panels[i].view.dialog_up());
        // The editor's own dialogs and Save As hold their own keyboard (E6's Cancel); the Git
        // tab's Find holds it while it types, as in `panels_ui`.
        let modal = git_modal
            || (self.editing.as_ref()).is_some_and(|e| e.save_as.is_some() || e.view.asking());
        let git_find =
            (self.git_focused()).is_some_and(|i| self.git.panels[i].view.find_has_keys(&ctx));
        let holds = !modal && !git_find && !self.ops.holds_keyboard();
        // While it holds the keyboard a click elsewhere leaves it there, as egui's completion
        // popup keeps its field's (`text_edit/completion.rs`): egui's surrender on a click,
        // asked back at once, would interrupt the composition, and winit's marked text — the
        // syllable — would be gone with it (`set_ime_allowed`). A field clicked still takes it.
        let surrender = ctx.options(|o| o.input_options.surrender_focus_on);
        if holds {
            ctx.options_mut(|o| o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Never);
        }
        let resp = ui.interact(area, list_id(), Sense::focusable_noninteractive());
        ctx.options_mut(|o| o.input_options.surrender_focus_on = surrender);
        if modal {
            ctx.memory_mut(|m| m.surrender_focus(list_id()));
        } else if holds && ctx.memory(|m| m.focused()) != Some(list_id()) {
            resp.request_focus();
        }
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                list_id(),
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
        let wide = cells::ambiguous_wide(&ctx);
        let last = grid.rows - 1;
        let middle = Cells::new(0, 1, grid.cols, grid.rows - 2);
        // The title row: chrome's — the program's block, the mode button, the views, the clock —
        // the editor's menus and views over its start.
        let title = grid.rect(Cells::new(0, 0, grid.cols, 1));
        // The views (08 §8): F9 armed shows them in the warn colour (§6.4).
        let strip = self.editing.as_mut().map(|e| {
            let strip = chrome::Strip {
                slots: [Some("Text"), Some("Hex"), Some("Raw")],
                on: Some("Text"),
                armed: e.views_armed,
            };
            e.view.set_strip(Some(strip.clone()));
            strip
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(title), |ui| {
            chrome::title_row_with(ui, "", strip.as_ref())
        });
        if let Some(slot) = chrome::take_strip_click(&ctx) {
            self.editor_leave(&ctx, Leaving::Views(slot));
        }
        let ups = self.git_dialogs_up();
        let Some(shown) = self.shown.clone() else {
            return;
        };
        let column_w = self.split.here(&ctx, split::Of::Column, &grid);
        let column = Cells::new(0, 1, column_w, middle.height);
        let pressed_at = ui.input(|i| {
            (i.pointer.any_pressed())
                .then(|| i.pointer.interact_pos())
                .flatten()
        });
        let frame = match &shown {
            [view::Content::Git(a), view::Content::Git(_)] => {
                self.git_ui(ui, 0, &grid, middle, a, &ups);
                None
            }
            [view::Content::Editor, _] => Some(middle),
            [col, _] => {
                cells::keep(&ctx, true);
                match col {
                    view::Content::Git(top) => self.git_ui(ui, 0, &grid, column, top, &ups),
                    view::Content::NoWorkTree => self.no_work_tree(ui, &grid, column),
                    _ => self.panel_cells(ui, self.active, &grid, column),
                }
                split::offer(ui, split::Of::Column, &grid, 1..last, column_w);
                cells::keep(&ctx, false);
                for (at, tab) in self.column_tabs(ui, &grid, column) {
                    let id = ui.scope_id().with(("sopen-column-tab", at.x));
                    if ui.interact(grid.rect(at), id, Sense::CLICK).clicked() {
                        self.column_tab(tab);
                    }
                }
                Some(Cells::new(column_w, 1, grid.cols - column_w, middle.height))
            }
        };
        // A dialog of the window's over the editor holds the keys — Save As, a file operation's
        // (the Dir tab's F7, F2, `+`, its question or report), the Git tab's, F12's question:
        // what is composed is the dialog's field's, so the text draws none and sets no input
        // method (E20). A press in the edit window still gives the text the keys, for the pass
        // after the dialog its backdrop's click closes.
        let held = self.ops.holds_keyboard()
            || self.git_dialog_up(None)
            || self.switch_asking()
            || (self.editing.as_ref()).is_some_and(|e| e.save_as.is_some());
        // A press in the column gives it the keyboard; one in the edit window, the editor.
        if let (Some(pos), Some(e)) = (pressed_at, self.editing.as_mut()) {
            let in_rect = |c: Cells| on_pane(grid.rect(c), pos);
            if frame.is_some_and(in_rect) && !e.view.asking() {
                e.focus = Focus::Text;
                self.git.focus = false;
            } else if frame.is_some() && in_rect(column) && !e.view.asking() {
                e.focus = Focus::Column;
                self.git.focus = e.layout.tab == view::Tab::Git && e.layout.repo.is_some();
            }
            e.view.set_focused(e.focus == Focus::Text);
        }
        let status = self.status_line();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        e.view.set_covered(held);
        let mut buf = Buffer::empty(grid.all());
        // The editor's menus and views on the title row, left of where chrome's row put its
        // mode button (`chrome::mode_clock_rect`, the cells a receipt leaves blank): the editor
        // keeps its views that many cells from its own clock, so both stand alike.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let clock = chrome::local_tm(now).map_or(0, |tm| {
            cells::width(&format!("│{}", chrome::clock_text(tm.tm_hour, tm.tm_min))) as u16
        });
        let room = chrome::mode_clock_rect(&ctx)
            .map(|r| ((r.left() - area.left()) / chrome::CELL.x).round().max(0.0) as u16)
            .unwrap_or_else(|| grid.cols.saturating_sub(MODE_RESERVE + clock + 1))
            .min(grid.cols);
        e.view
            .set_title_reserve(grid.cols.saturating_sub(clock + 1).saturating_sub(room));
        e.view.title_cells(&mut buf, 0, grid.cols, wide);
        for x in room..grid.cols {
            buf[(x, 0)].reset();
        }
        let caret = match frame {
            Some(frame) => e.view.window_cells(ui, &grid, &mut buf, frame),
            None => None,
        };
        let save = match e.focus {
            Focus::Text => e.view.status_cells(&mut buf, last, grid.cols, wide),
            Focus::Column => {
                let p = chrome::PALETTE;
                cells::fill(
                    &mut buf,
                    Cells::new(0, last, grid.cols, 1),
                    Pen::new(p.text, p.back),
                );
                let room = usize::from(grid.cols.saturating_sub(2));
                let color = if status.error { p.error } else { p.text };
                let text = cells::fit_start(&status.text, room);
                cells::put(&mut buf, 1, last, &text, room, Pen::new(color, p.back));
                None
            }
        };
        let caret = e.view.dialogs_ui(ui, &grid, &mut buf, (0, last), caret);
        if let Some(save) = save.filter(|_| !e.view.asking()) {
            let id = ui.scope_id().with("sopen-edit-save");
            if ui
                .interact(grid.rect(save), id, egui::Sense::CLICK)
                .clicked()
            {
                let command = e.view.press(&Press::PromptSave);
                self.editor_command(&ctx, command);
            }
        }
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        e.view.paint(ui, &grid, &buf, caret);
        crate::gui::set_editor_keys(&ctx, e.focus == Focus::Text);
        ctx.request_repaint_after(Duration::from_secs(60));
    }

    /// The column's tabs in its top border (12 §6.3): `[Dir]─Git─` or `─Dir─[Git]`, the chosen
    /// one in the bar's colours, over the border the column's list or panel drew; each name's
    /// cells, its tab's button.
    fn column_tabs(&self, ui: &egui::Ui, grid: &Grid, column: Cells) -> Vec<(Cells, view::Tab)> {
        let Some(e) = self.editing.as_ref() else {
            return Vec::new();
        };
        if column.width < 12 {
            return Vec::new();
        }
        let p = chrome::PALETTE;
        let active = e.focus == Focus::Column;
        let (line, corners) = match active {
            true => ("═", ["╔", "╗"]),
            false => ("─", ["┌", "┐"]),
        };
        let edge = match active {
            true => p.frame_active.color,
            false => p.frame_idle.color,
        };
        let edge = Pen::new(edge, p.back);
        let (x, y) = (column.x, column.y);
        let mut buf = Buffer::empty(Cells::new(x, y, column.width, 1));
        cells::put(&mut buf, x, y, corners[0], 1, edge);
        for at in x + 1..column.right() - 1 {
            cells::put(&mut buf, at, y, line, 1, edge);
        }
        cells::put(&mut buf, column.right() - 1, y, corners[1], 1, edge);
        let on = Pen::new(p.bar_text, p.bar);
        let parts: [(&str, Pen, Option<view::Tab>); 4] = match e.layout.tab {
            view::Tab::Dir => [
                ("[Dir]", on, Some(view::Tab::Dir)),
                (line, edge, None),
                ("Git", edge, Some(view::Tab::Git)),
                (line, edge, None),
            ],
            view::Tab::Git => [
                (line, edge, None),
                ("Dir", edge, Some(view::Tab::Dir)),
                (line, edge, None),
                ("[Git]", on, Some(view::Tab::Git)),
            ],
        };
        let mut at = x + 1;
        let mut names = Vec::new();
        for (text, pen, tab) in parts {
            let w = cells::put(&mut buf, at, y, text, 8, pen) as u16;
            if let Some(tab) = tab {
                names.push((Cells::new(at, y, w, 1), tab));
            }
            at += w;
        }
        cells::paint(&ui.painter_at(grid.rect(column)), grid.origin, &buf, None);
        names
    }

    /// A click on a tab's name: that tab, the column with the keyboard (12 §6.3).
    fn column_tab(&mut self, tab: view::Tab) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        e.layout.tab = tab;
        e.focus = Focus::Column;
        e.view.set_focused(false);
        self.git.focus = tab == view::Tab::Git && e.layout.repo.is_some();
        self.moved_at = None;
    }

    /// The Git tab outside a work tree (12 §6.3).
    fn no_work_tree(&self, ui: &egui::Ui, grid: &Grid, column: Cells) {
        let p = chrome::PALETTE;
        let active = self
            .editing
            .as_ref()
            .is_some_and(|e| e.focus == Focus::Column);
        let mut buf = Buffer::empty(column);
        cells::fill(&mut buf, column, Pen::new(p.text, p.back));
        let inner = cells::frame(&mut buf, column, "", active);
        if inner.height > 0 {
            let room = usize::from(inner.width);
            cells::put(
                &mut buf,
                inner.x,
                inner.y,
                &cells::fit_start("not in a git work tree", room),
                room,
                Pen::new(p.dim, p.back),
            );
        }
        cells::paint(&ui.painter_at(grid.rect(column)), grid.origin, &buf, None);
    }

    /// Shift+F4 (12 E3), and F4 on a folder: VS Code or Zed, on a worker.
    pub(super) fn launch_external(&mut self, ctx: &egui::Context, abs: String, is_dir: bool) {
        self.ed.external = true;
        self.edit(ctx, abs, is_dir);
        self.ed.external = false;
    }

    /// The switch's part of the editor (10 §7.4, v4): its file and where it stood — from v5 its
    /// range with its kind (12 E41), wherever the caret is.
    pub(super) fn editor_part(&self) -> Option<switch_state::EditorState> {
        let e = self.editing.as_ref()?;
        let ed = e.view.editor();
        Some(switch_state::EditorState {
            file: e.abs.clone(),
            encoding: Some(ed.buffer().encoding().label().to_string()),
            guessed: e.guessed,
            caret: ed.caret(),
            anchor: None,
            range: ed.sel().block.map(switch_state::RangeState::of),
            top: e.view.top(),
            ovr: ed.overwrite(),
            tab: e.layout.tab,
            focus: match e.focus {
                Focus::Text => switch_state::EditorFocus::Text,
                Focus::Column => switch_state::EditorFocus::Column,
            },
            column: e.layout.column,
            wide: e.layout.wide,
        })
    }

    /// A given state's editor (v4): opened as F4 opens it, at its caret (`Reading::given`).
    pub(super) fn give_editor(&mut self, ctx: &egui::Context, part: switch_state::EditorState) {
        let name = crate::remote::split_parent(&part.file).1.to_string();
        self.ed.enc = (part.encoding.as_deref()).and_then(crate::encoding::Encoding::from_label);
        let file = part.file.clone();
        self.start_editor(ctx, file, name, From::List, Some(part.caret));
        if let Some(r) = self.ed.reading.as_mut() {
            r.given = Some(part);
        }
    }
}
