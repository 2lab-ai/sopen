//! The recovery row at F4 (`.prd/12-editor.md` §9.5, 07 §3; ED-recover): the journals an
//! earlier session left for the file are listed on the read's worker, after the read, and the
//! first is offered over the editor as its recovery row (`EditView::recover`, drawn in cells by
//! ED-dialogs, the keyboard on Later and Esc Later) — Restore · Later · Discard, the journal's
//! date and its size on the disk. F4, `SOPEN_STATE`'s `edit=` and a v4 switch's editor all open
//! through the same read, so the row comes up on each.
//!
//! - **The listing** ([`list`]) goes by the session's key: the host (`cache::host_key`: a
//!   remote labelled `local` apart from this machine) and the file's real path — the read's, or
//!   where the read failed (the file is gone) here its folder's real path and its name, on a
//!   remote the path the browser names, looked for in the local cache — so a journal outlives
//!   its file. It makes no connection: over nothing read the editor's `Origin` connects at
//!   Restore's or Discard's first use (E14). A read cancelled meanwhile offers nothing. A text
//!   journal's lock found taken is tried again for up to 500 ms (07 §3 "Recovery": a child
//!   another thread starts holds a copy of the descriptor until its exec); another kind's is
//!   never waited for. Each journal is read as Restore would read it (`Orphan::check_text`:
//!   sizes first, then hashes streamed, nothing held): one the model refuses — its generation
//!   names an original a later read replaced, a chunk is torn, no generation can be read — is
//!   offered refused, with Later and Discard only, never applied. One whose last generation is
//!   the file as last saved is offered as well, saying so: only the owner's Discard removes a
//!   journal (12 §9.5's "nothing else removes it", where 07 §3 removes one that holds no edit).
//! - **Restore** (`edit::file::restore`) rebuilds the buffer from the journal alone and the
//!   session takes the journal over: a new view on the restored editor, the `changed since` line
//!   where the file is not the one the edits were made against, the edits unsaved. A journal
//!   refused only when Restore is pressed comes back from `restore` with its lock still held
//!   and is offered again, refused.
//! - **Later** keeps the journal for the next F4; **Discard** removes it, a cut-off Save settled
//!   first (`file::discard`: only what it proves the Save's own is removed). Either brings up the
//!   next journal's row, else leaves the editor on the file as it is now — or, where the read
//!   failed, closes the editor as Esc does, the viewer F4 was pressed in back where one was kept
//!   and nothing opened where none was, the read's error on the status row.
//! - Restore and Discard run on the window's thread, as Save and Reload do here (Restore hashes
//!   the file whole when its size and mtime are the baseline's; both reconcile a cut-off Save
//!   from fresh reads): ED-progress's to move.

use super::*;
use crate::edit::file::{Recovery, Restoring};
use crate::gui::edit::{Kept, Recover};
use crate::journal::{Found, SaveFile};
use std::collections::VecDeque;
use std::path::Path;
use std::time::Instant;

/// How long a journal whose lock is taken is tried again (07 §3 "Recovery").
const LOCK_RETRY: Duration = Duration::from_millis(500);

/// A journal an earlier session left, as the row offers it.
pub(crate) struct Row {
    rec: Recovery,
    /// Why the model will not restore it; `None`: Restore is offered.
    refused: Option<String>,
}

/// What the listing found for the file F4 opens.
#[derive(Default)]
pub(crate) struct Listed {
    /// Newest first.
    rows: Vec<Row>,
    /// The file the journals are of: its real path.
    target: String,
}

impl Listed {
    /// Where the read failed: whether there is a row to offer over nothing read.
    pub(super) fn offers(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The read's failure, and where the journals offered nowhere stay.
    pub(super) fn unoffered(&self, why: String) -> String {
        match self.rows.first() {
            Some(row) => format!(
                "{why}; its unsaved edits stay kept at {} for the next F4",
                crate::gui::binary::tilde(row.rec.orphan.dir())
            ),
            None => why,
        }
    }

    pub(super) fn target(&self) -> &str {
        &self.target
    }
}

/// The editor's `Origin` where nothing was read (the file is gone): here the local disk; on a
/// remote (`label`) one that connects at its first use (E14, as a lent stream's editor's does),
/// so the listing made no connection and Restore's checks make the first. Nothing was stat'ed:
/// the editor's Saves check its session's baseline, never this `Origin`'s stat.
pub(super) fn unread_origin(connect: Connect, label: Option<String>, listed: &Listed) -> Origin {
    let gone = Stat {
        is_dir: false,
        is_file: false,
        is_symlink: false,
        size: 0,
        mtime: std::time::UNIX_EPOCH,
        mode: 0,
        uid: None,
        gid: None,
        missing: Some("size"),
        sha256: None,
    };
    let target = listed.target.clone();
    match label {
        None => Origin::new(
            Box::new(crate::remote::LocalFs::new()),
            None,
            None,
            target,
            gone,
        ),
        Some(label) => {
            let (fs, reconnect) = SaveSlot::new(Placeholder::YES).origin_fs(connect);
            Origin::new(fs, Some(reconnect), Some(label), target, gone)
        }
    }
}

/// The rows of the editor's file still to answer, the first one up.
pub(crate) struct Recovering {
    rows: VecDeque<Row>,
    /// The read failed (why): Later and Discard close the editor with it.
    unread: Option<String>,
    /// The Enter viewer F4 was pressed in waits behind the row (in `Around::behind`): given back
    /// by Later or Discard over nothing read, gone once Restore has the edits.
    parked: bool,
}

/// The journals of the file `abs` that sessions now gone left, on the read's worker after the
/// read (`read` its result; `around` the browser's host label and cache). It makes no
/// connection: where the read failed, a remote's journals are looked for in the local cache by
/// the path the browser names (the editor's `Origin` connects at Restore's first use). Nothing
/// once the read was cancelled.
pub(super) fn list(
    read: &Result<Opened, String>,
    abs: &str,
    (label, cache): &(Option<String>, PathBuf),
    cancel: &AtomicBool,
) -> Listed {
    if cancel.load(Ordering::Relaxed) {
        return Listed::default();
    }
    let host = &crate::cache::host_key(label.as_deref());
    let target = match (read, label) {
        (Ok(opened), _) => opened.read.path.clone(),
        // Here: the folder's real path costs no connection.
        (Err(_), None) => real_path(&mut crate::remote::LocalFs::new(), abs),
        (Err(_), Some(_)) => abs.to_string(),
    };
    let rows = rows(cache, host, &target, cancel);
    // Cancelled meanwhile (Esc, another F4, the window gone): nothing is offered, and the
    // journals' locks go with the rows.
    if cancel.load(Ordering::Relaxed) {
        return Listed::default();
    }
    Listed { rows, target }
}

/// `abs` by its real path; a file that is gone by its folder's and its name.
fn real_path(fs: &mut dyn RemoteFs, abs: &str) -> String {
    if let Ok(real) = fs.realpath(abs) {
        return real;
    }
    let (dir, name) = crate::remote::split_parent(abs);
    match fs.realpath(dir) {
        Ok(dir) => crate::remote::join(&dir, name),
        Err(_) => abs.to_string(),
    }
}

/// The text journals of `target` on `host`, each read as Restore would read it — tried again for
/// a while where a text journal of the file is still locked ([`waits`]).
fn rows(cache: &Path, host: &str, target: &str, cancel: &AtomicBool) -> Vec<Row> {
    let jfs = crate::journal::disk();
    let started = Instant::now();
    let recs = loop {
        let recs = file::recoveries(&jfs, cache, host, target).unwrap_or_else(|e| {
            crate::debug!("journal: no listing: {e:#}");
            Vec::new()
        });
        if !waits(cache, host, target, &recs)
            || started.elapsed() >= LOCK_RETRY
            || cancel.load(Ordering::Relaxed)
        {
            break recs;
        }
        drop(recs);
        std::thread::sleep(Duration::from_millis(50));
    };
    recs.into_iter().map(checked).collect()
}

/// Whether a text journal of the file is on disk that the listing `recs` did not take: locked
/// by a session that may be ending (07 §3 "Recovery": a child another thread starts holds a copy
/// of the lock's descriptor until its exec). Counted after the listing, so one it removed (it held
/// nothing) is not waited for; another kind's journal is the hex, image or media window's, and one
/// whose generation cannot be read holds nothing to wait for.
fn waits(cache: &Path, host: &str, target: &str, recs: &[Recovery]) -> bool {
    let taken: Vec<&Path> = recs.iter().map(|r| r.orphan.dir()).collect();
    crate::journal::this_files_journals(cache, host, target)
        .into_iter()
        .filter(|dir| !taken.contains(&dir.as_path()))
        .any(|dir| crate::journal::kind_of(&dir) == Some(crate::journal::Kind::Text))
}

/// A journal as Restore would read it: offered, or refused — no generation can be read, its
/// original or a chunk is not the one its generation names (`Orphan::check_text`: sizes, then
/// streamed hashes, no copy of it held). One at its saved state is offered too (`kept` says so),
/// and one whose save record cannot be read is an unknown outcome Restore names and ends (07
/// §3.1): only the owner's Discard removes a journal.
fn checked(rec: Recovery) -> Row {
    let refused = match &rec.orphan.found {
        Found::Unusable { why, .. } => Some(why.clone()),
        Found::Edits(_) => rec.orphan.check_text().err().map(|e| format!("{e:#}")),
    };
    Row { rec, refused }
}

/// `2026-11-20 11:42 UTC`.
fn when(t: std::time::SystemTime) -> String {
    let r = crate::cache::rfc3339(t);
    format!("{} {} UTC", &r[..10], &r[11..16])
}

/// What the row says of `row` (07 §3's row, 12 §9.5's size beside its date): `more` journals
/// after it; `unread`, why the file cannot be read now.
fn kept(row: &Row, more: usize, unread: Option<&str>, name: &str) -> Kept {
    let dir = crate::gui::binary::tilde(row.rec.orphan.dir());
    let size = crate::human(row.rec.size);
    let line = match row.rec.date {
        Some(t) => format!(
            "unsaved edits from {} ({size} on disk) kept at {dir}",
            when(t)
        ),
        None => format!("unsaved edits ({size} on disk) kept at {dir}"),
    };
    let refused = row.refused.as_ref().map(|why| {
        format!(
            "not restored: {why}. Later keeps it at {dir} for the next F4, untouched; \
             Discard deletes it"
        )
    });
    let mut notes = Vec::new();
    if let Some(why) = unread {
        notes.push(format!(
            "{name} cannot be read now ({why}): Restore rebuilds the edits from the journal \
             alone; Later and Discard close the editor"
        ));
    }
    if !matches!(row.rec.orphan.save, SaveFile::None) {
        notes.push(
            "a save of these edits was cut off: Restore and Discard settle it first — removing \
             only what they prove was the save's own (its temporary file, its link, the version \
             it displaced) and naming any other file — and say what to check"
                .to_string(),
        );
    } else if row.rec.saved() {
        notes.push(
            "its last generation is the file as last saved: nothing unsaved is in it".to_string(),
        );
    }
    notes.extend(row.rec.orphan.notes.iter().cloned());
    if more > 0 {
        notes.push(format!(
            "{more} more kept from other sessions, offered after this one"
        ));
    }
    Kept {
        line,
        refused,
        notes,
    }
}

impl Browser {
    /// The editor just opened offers the journals `listed` found, the first one's row up
    /// (`unread`: why the read failed — nothing is behind the row then).
    pub(super) fn recovery_offer(&mut self, listed: Listed, unread: Option<String>, parked: bool) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if listed.rows.is_empty() {
            return;
        }
        e.recovery = Some(Recovering {
            rows: listed.rows.into(),
            unread,
            parked,
        });
        self.recovery_show();
    }

    /// The row of the first journal still to answer, over the editor.
    fn recovery_show(&mut self) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let Some(r) = e.recovery.as_ref() else {
            return;
        };
        let Some(row) = r.rows.front() else {
            return;
        };
        let said = kept(row, r.rows.len() - 1, r.unread.as_deref(), &e.name);
        e.view.recover(said);
    }

    /// What the row chose (`Chosen::Recover`) for its journal; then the next one's row, or the
    /// row is done.
    pub(super) fn recovery_answer(&mut self, ctx: &egui::Context, answer: Recover) {
        let label = self.label.clone();
        let cache = self.cache.clone();
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let Some(r) = e.recovery.as_mut() else {
            return;
        };
        let Some(row) = r.rows.pop_front() else {
            return;
        };
        let dir = crate::gui::binary::tilde(row.rec.orphan.dir());
        // Restore and Discard read the file: the `Origin` connects at its first use (E14). With
        // no connection the row stays, its journal untouched.
        let fs = match answer {
            Recover::Later => None,
            Recover::Restore if row.refused.is_some() => None,
            Recover::Restore | Recover::Discard => match e.fs.fs() {
                Ok(fs) => Some(fs),
                Err(why) => {
                    let line = format!("{}; the edits stay at {dir}", crate::stream::explain(&why));
                    r.rows.push_front(row);
                    e.view.say(Said::Refused(line));
                    return;
                }
            },
        };
        let said = match (answer, fs) {
            (Recover::Restore, Some(fs)) => {
                let restored = file::restore(
                    row.rec,
                    fs,
                    label.as_deref(),
                    &cache,
                    crate::journal::disk(),
                    e.guessed,
                );
                match restored {
                    Ok(Restoring::Restored(back)) => {
                        self.recovery_install(*back);
                        return;
                    }
                    // A Save it recorded as cut off had landed, nothing kept after it: the
                    // journal is gone, the file holds the edits.
                    Ok(Restoring::Landed(lines)) => Said::Warned(lines.join("; ")),
                    // Refused before anything changed: the Recovery comes back, its lock never
                    // let go, and is offered again, refused.
                    Ok(Restoring::Refused { rec, why }) => {
                        let said = Said::Refused(format!("not restored: {why}"));
                        r.rows.push_front(Row {
                            rec: *rec,
                            refused: Some(why),
                        });
                        said
                    }
                    // Failed once the cut-off Save was being settled: what it settled is said
                    // with why, and the journal stays for the next F4.
                    Err(why) => {
                        Said::Refused(format!("not restored: {why:#}; the edits stay at {dir}"))
                    }
                }
            }
            // A Save it records as cut off is settled first (its provable temp removed, any
            // other named), so nothing of it is left beside the file unnamed.
            (Recover::Discard, Some(fs)) => match file::discard(row.rec, fs, label.as_deref()) {
                Ok(lines) => Said::Warned(
                    std::iter::once(format!("deleted the unsaved edits kept at {dir}"))
                        .chain(lines)
                        .collect::<Vec<_>>()
                        .join("; "),
                ),
                Err(why) => Said::Refused(format!(
                    "the edits kept at {dir} could not be deleted: {why:#}"
                )),
            },
            _ => Said::Warned(format!(
                "the unsaved edits stay kept at {dir} — offered again at the next F4"
            )),
        };
        self.recovery_next(ctx, said);
    }

    /// The next journal's row; else the row is done — the editor stays on the file as it is,
    /// saying what became of the journal (`said`), or, the read having failed, goes as Esc takes
    /// it — the viewer F4 was pressed in back where there was one, nothing opened — the read's
    /// error and `said` on the status row.
    fn recovery_next(&mut self, ctx: &egui::Context, said: Said) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        if e.recovery.as_ref().is_some_and(|r| !r.rows.is_empty()) {
            e.view.say(said);
            self.recovery_show();
            return;
        }
        let Some(why) = e.recovery.take().and_then(|r| r.unread) else {
            e.view.say(said);
            return;
        };
        let (Said::Warned(note) | Said::Refused(note) | Said::Asked(note)) = said;
        // Esc's way back opens the file's viewer again where F4 came from one: with nothing kept
        // behind the row (F4 waited for that viewer's prompt, which closed it), there is nothing
        // to go back to, and the file cannot be read — so nothing opens (§9.5).
        if self.ed.behind.is_none() {
            e.from = From::List;
        }
        self.close_editor(ctx, Leaving::Leave);
        self.status = Status::error(format!("{why} — {note}"));
    }

    /// Restore's buffer in the editor: a new view on the restored editor — the caret, the top
    /// row, Insert or Overwrite and the keyboard as they were — and its session, whose journal the
    /// next keep goes on writing; any other journal of the file stays for its next F4.
    fn recovery_install(&mut self, back: file::Restored) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let file::Restored {
            mut editor,
            session,
            mut lines,
        } = back;
        let was = e.view.editor();
        editor.place(was.caret().min(editor.buffer().len()), false);
        if was.overwrite() != editor.overwrite() {
            editor.toggle_insert();
        }
        let mut view = EditView::new(editor, &e.name, e.backend, e.guessed);
        view.set_top(e.view.top());
        view.set_focused(e.focus == Focus::Text);
        view.set_file(FileState {
            shown: session.show(session.target()),
            can_replace: e.fs.can_replace(),
            journal: session.journal_dir().map(Path::to_path_buf),
            running: false,
        });
        if let Some(line) = view.editor().opening_line(&e.name) {
            lines.insert(0, line);
        }
        let recovering = e.recovery.take();
        let left = recovering.as_ref().map_or(0, |r| r.rows.len());
        // The Enter viewer kept behind the row goes, as it does once the editor opens on a read.
        let parked = recovering.is_some_and(|r| r.parked);
        if left > 0 {
            lines.push(format!(
                "{left} more kept from other sessions, offered at the next F4"
            ));
        }
        if !lines.is_empty() {
            view.say(Said::Warned(lines.join("; ")));
        }
        e.view = view;
        e.session = Some(session);
        (e.kept, e.keeping, e.seen) = (None, false, None);
        if let Some(behind) = parked.then(|| self.ed.behind.take()).flatten() {
            let on_screen = self.viewer.replace(behind);
            self.drop_viewer();
            self.viewer = on_screen;
        }
    }
}

#[cfg(test)]
mod tests;
