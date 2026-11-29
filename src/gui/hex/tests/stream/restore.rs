//! Restore over a stream (07 §3, §3.1, §11): its bytes land as their pages arrive. What waits
//! while they land, when a row's save record ends, and what a Restore that cannot put every byte
//! in gives back — each journal compared whole, file by file ([`journal_files`]).

use super::*;
use crate::gui::binary::tilde;
use crate::gui::browser::shown_wrapped;
use crate::remote::{Completion, Ranged, Refused, Ticket, Wake};

/// A link that holds what comes from the first read reaching `from` or past it on — that read
/// and every completion after it, in their order, as a slow link would — until the gate opens
/// ([`Gate`]).
struct Held {
    inner: Box<dyn Ranged>,
    from: u64,
    open: Arc<AtomicBool>,
    held: VecDeque<Completion>,
}

impl Ranged for Held {
    fn path(&self) -> &str {
        self.inner.path()
    }

    fn opened(&self) -> Stat {
        self.inner.opened()
    }

    fn read(&mut self, off: u64, len: u32) -> Ticket {
        self.inner.read(off, len)
    }

    fn fstat(&mut self) -> Ticket {
        self.inner.fstat()
    }

    fn stat_path(&mut self) -> Ticket {
        self.inner.stat_path()
    }

    fn pending(&self) -> usize {
        self.inner.pending() + self.held.len()
    }

    fn next(&mut self, timeout: Option<Duration>) -> Option<Completion> {
        loop {
            if self.open.load(Ordering::SeqCst) {
                if let Some(c) = self.held.pop_front() {
                    return Some(c);
                }
            }
            let c = self.inner.next(timeout)?;
            let reaches =
                matches!(c.asked, Asked::Read { off, len } if off + u64::from(len) > self.from);
            if self.open.load(Ordering::SeqCst) || (self.held.is_empty() && !reaches) {
                return Some(c);
            }
            self.held.push_back(c);
        }
    }

    fn waker(&self) -> Wake {
        self.inner.waker()
    }

    fn now(&self) -> Instant {
        self.inner.now()
    }

    fn reopen(self: Box<Self>, path: &str) -> std::result::Result<Box<dyn Ranged>, Refused> {
        self.inner.reopen(path)
    }

    fn into_connection(self: Box<Self>) -> Box<dyn RemoteFs + Send> {
        self.inner.into_connection()
    }

    fn close(self: Box<Self>) {
        self.inner.close()
    }
}

/// The gate of a [`Held`] transport. Opened, what it held arrives; opened when dropped too (a
/// test that fails first).
struct Gate {
    open: Arc<AtomicBool>,
    wake: Arc<Mutex<Option<Wake>>>,
}

impl Gate {
    fn open(&self) {
        self.open.store(true, Ordering::SeqCst);
        if let Some(wake) = self.wake.lock().unwrap().as_ref() {
            wake.wake();
        }
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.open();
    }
}

/// A journal's folder and its files.
type Left = (PathBuf, BTreeMap<String, Vec<u8>>);

/// "AB" at 0x1000 and "CD" at 0x30000.
const AB_CD: &[(u64, u8)] = &[(0x1000, 0xAB), (0x30000, 0xCD)];
/// Two bytes past the first screen's reads: none of them lands while the gate at 0x30000 holds.
const HELD: &[(u64, u8)] = &[(0x30000, 0xCD), (0x40010, 0xEF)];
/// Where the gate of [`window_held`] holds the reads.
const FROM: u64 = 0x30000;

/// A window on `ed`'s file and cache in place of the one there (which ends as a kill ends it),
/// its stream's reads at `from` or past it held, its rows listed.
fn window_held(ed: &mut Ed, from: u64) -> Gate {
    let gate = Gate {
        open: Arc::new(AtomicBool::new(false)),
        wake: Arc::default(),
    };
    let (open, wake) = (gate.open.clone(), gate.wake.clone());
    let moved = Moved::default();
    let wrap = move |inner: Box<dyn Ranged>| -> Box<dyn Ranged> {
        *wake.lock().unwrap() = Some(inner.waker());
        Box::new(Held {
            inner,
            from,
            open,
            held: VecDeque::new(),
        })
    };
    let (source, win) = window_with(ed.tmp.path(), &ed.remote, Side::Local, None, &moved, wrap);
    std::mem::replace(&mut ed.win, win).crash();
    ed.source = source;
    ed.moved = moved;
    ed.drv = Driver::new(760.0, 560.0);
    ed.ready();
    ed.frames(3);
    gate
}

/// The rows of journals an earlier session left (`record`: each with a cut-off Save's record
/// and the generation it names beside its current one), each holding one of `journals`, and a
/// window over them whose reads at [`FROM`] or past it are held.
fn rows_left(journals: &[&[(u64, u8)]], record: bool) -> (Ed, Gate, Vec<Left>) {
    let mut ed = ed(&body());
    let cache = ed.tmp.path().join("cache");
    let left: Vec<Left> = (journals.iter())
        .map(|edits| left_journal(&cache, "host", &ed.remote, edits, record))
        .collect();
    let gate = window_held(&mut ed, FROM);
    assert_eq!(ed.win.rows.len(), journals.len(), "{:?}", ed.rows());
    (ed, gate, left)
}

/// Restore pressed on the row of the journal at `dir`.
fn restore(ed: &mut Ed, dir: &Path) {
    let i = (ed.win.rows.iter())
        .position(|r| matches!(r, Row::Edits { orphan, .. } if orphan.dir() == dir))
        .unwrap_or_else(|| panic!("no row of {}: {:?}", dir.display(), ed.rows()));
    ed.win.row_action(i, RowAction::Restore);
    ed.frames(2);
}

/// Until every byte queued has landed or been refused.
fn landed(ed: &mut Ed) {
    ed.drv
        .until(&mut ed.win, 60, |w| w.state_patches.is_empty());
    ed.frames(2);
}

/// The line under the grid that names a journal a Restore gave back.
fn given_back(left: &str, dir: &Path) -> String {
    format!(
        "{left} not put in — the restore's journal stays on disk at {} for the next open",
        tilde(dir)
    )
}

/// 07 §3, §11 (bound 1 here): a Restore that reaches the bound puts in what fits, says how many
/// bytes were not put in, and gives the journal it took over back exactly as it was, every file
/// of it — a line under the grid names it. The window keeps the byte that went in in a journal
/// of its own, which a Save or a Discard then ends; the row's journal stays as it was through
/// both, and the next open offers it again under its checks.
#[test]
fn a_restore_past_the_bound_gives_its_journal_back_whole() {
    for save in [true, false] {
        let (mut ed, gate, rows) = rows_left(&[AB_CD], true);
        gate.open();
        let (row, whole) = rows[0].clone();
        ed.win.doc.set_edit_cap(1);
        restore(&mut ed, &row);
        landed(&mut ed);
        assert_eq!(
            ed.win.status.text,
            "too many changes for one save; 1 byte not put in — the restore's journal stays on \
             disk for the next open",
            "save={save}"
        );
        assert_eq!(ed.win.doc.byte(0x1000), Some(0xAB), "the first is in");
        assert_eq!(journal_files(&row), whole, "save={save}: given back");
        let notice = given_back("1 byte", &row);
        assert!(shown_wrapped(&ed.drv, &notice), "save={save}: {notice}");
        ed.kept();
        let own = ed.win.journal_dir.clone().expect("a journal of its own");
        assert_ne!(own, row, "save={save}");
        assert_eq!(kept_in(&own).0, ["0x1000: AB was 50"], "save={save}");
        if save {
            ed.save();
            assert!(
                ed.win.status.text.starts_with("saved "),
                "{}",
                ed.win.status.text
            );
            assert_eq!(bytes_at(&ed.remote, 0x1000, 1), [0xAB]);
        } else {
            assert!(!ed.win.close_requested());
            ed.frames(2);
            ed.drv.click_text(&mut ed.win, "[ Discard ]");
            assert!(ed.win.discard && ed.win.close_ok);
            let win = std::mem::replace(
                &mut ed.win,
                window_on(ed.tmp.path(), &ed.remote, Side::Local, None, &ed.moved).1,
            );
            drop(win);
        }
        assert_eq!(
            ed.journals(),
            std::slice::from_ref(&row),
            "save={save}: the window's own journal ends, the row's stays"
        );
        assert_eq!(journal_files(&row), whole, "save={save}");
        // The next open offers the row again, under its checks: after the Save the page under
        // its first byte changed.
        ed.reopen();
        let rows = ed.rows();
        let again = rows
            .iter()
            .find(|l| l.contains("(2 bytes changed)"))
            .unwrap_or_else(|| panic!("save={save}: {rows:?}"));
        assert_eq!(
            again.contains("— not restored: "),
            save,
            "save={save}: {again}"
        );
    }
}

/// 07 §3: an edit typed after a Restore that could not put every byte in is kept like any other
/// — with the byte that went in, in the window's own journal — so a kill loses neither; the
/// row's journal is the next open's to offer, as it was.
#[test]
fn an_edit_after_a_partial_restore_survives_a_kill() {
    let (mut ed, gate, rows) = rows_left(&[AB_CD], true);
    gate.open();
    let (row, whole) = rows[0].clone();
    ed.win.doc.set_edit_cap(1);
    restore(&mut ed, &row);
    landed(&mut ed);
    ed.win.doc.set_edit_cap(EDITS);
    ed.goto(0x20);
    ed.typed("12");
    ed.kept();
    let own = ed.win.journal_dir.clone().expect("a journal of its own");
    assert_ne!(own, row);
    ed.reopen();
    assert_eq!(
        kept_in(&own).0,
        ["0x20: 12 was 20", "0x1000: AB was 50"],
        "what the window held"
    );
    assert_eq!(journal_files(&row), whole, "the row's journal changed");
    let rows = ed.rows();
    assert_eq!(
        rows.iter()
            .filter(|l| l.contains("(2 bytes changed)"))
            .count(),
        2,
        "{rows:?}"
    );
}

/// 07 §3: a kill after a Restore gave its journal back and before the window's first generation
/// of its own: the byte that went in is lost with the window, as an edit is before its first
/// generation — and is still in the row's journal, which is as it was and offered again.
#[test]
fn a_kill_before_the_windows_own_first_generation_leaves_the_row_whole() {
    let (mut ed, gate, rows) = rows_left(&[AB_CD], true);
    gate.open();
    let (row, whole) = rows[0].clone();
    ed.win.tick_held = true;
    ed.win.doc.set_edit_cap(1);
    restore(&mut ed, &row);
    landed(&mut ed);
    assert_eq!(ed.win.doc.byte(0x1000), Some(0xAB));
    assert!(
        ed.win.journal_dir.is_none(),
        "given back, none of its own yet"
    );
    ed.reopen();
    assert_eq!(ed.journals(), std::slice::from_ref(&row));
    assert_eq!(journal_files(&row), whole);
    let rows = ed.rows();
    assert!(
        rows.iter()
            .any(|l| l.contains("(2 bytes changed)") && !l.contains("— not restored: ")),
        "{rows:?}"
    );
}

/// 07 §3, §3.1: a row whose Save's outcome is unknown keeps that record until Restore has put
/// every byte in. Its first byte on the first screen, in at once; its last page held on its way
/// for frames, a focus loss and a Save pressed: the record and the whole journal are as they
/// were. Let go, both bytes are in and the record ends.
#[test]
fn a_restore_ends_a_rows_save_record_only_once_every_byte_is_in() {
    let (mut ed, gate, rows) = rows_left(&[&[(0x40, 0xAB), (0x30000, 0xCD)]], true);
    let (row, whole) = rows[0].clone();
    assert!(
        ed.rows()[0].contains("a save was cut off"),
        "{:?}",
        ed.rows()
    );
    restore(&mut ed, &row);
    ed.drv.until(&mut ed.win, 60, |w| {
        w.doc.patches().get(&0x40) == Some(&0xAB)
    });
    assert_eq!(ed.win.state_patches.len(), 1, "the last is held");
    ed.frames(10);
    ed.drv.focused = false;
    ed.frames(1);
    ed.drv.focused = true;
    ed.frames(1);
    ed.key(Key::S, command(false));
    ed.frames(2);
    assert!(ed.win.job.is_none(), "a Save started");
    assert_eq!(ed.win.state_patches.len(), 1, "the last is held");
    assert!(row.join("save").exists(), "the record went");
    assert_eq!(journal_files(&row), whole, "the journal changed");
    gate.open();
    landed(&mut ed);
    assert_eq!(ed.win.status.text, "restored 2 bytes");
    assert_eq!(ed.win.doc.byte(0x30000), Some(0xCD));
    assert!(!row.join("save").exists(), "the record stays");
    assert_eq!(ed.win.journal_dir.as_ref(), Some(&row), "taken over");
}

/// A Restore whose bytes are all held on their way ([`HELD`]): the window, the gate and the
/// row's journal.
fn landing() -> (Ed, Gate, Left) {
    let (mut ed, gate, rows) = rows_left(&[HELD], true);
    let row = rows[0].clone();
    restore(&mut ed, &row.0);
    ed.frames(3);
    assert_eq!(ed.win.state_patches.len(), 2, "none has landed");
    (ed, gate, row)
}

const PUTTING_BACK: &str = "your edits are still being put back";

/// 07 §3: while restored bytes land nothing is journaled, so nothing is edited either — a typed
/// byte, undo and redo each say why, as during a Save; once they are in, typing goes.
#[test]
fn edits_wait_while_restored_bytes_land() {
    let (mut ed, gate, (row, whole)) = landing();
    let first = ed.win.doc.byte(0);
    ed.typed("12");
    assert_eq!(ed.win.status.text, PUTTING_BACK);
    assert_eq!(ed.win.doc.byte(0), first, "typed over");
    ed.win.status = Status::default();
    ed.key(Key::Z, command(false));
    assert_eq!(ed.win.status.text, PUTTING_BACK, "undo");
    ed.win.status = Status::default();
    ed.key(Key::Z, command(true));
    assert_eq!(ed.win.status.text, PUTTING_BACK, "redo");
    assert_eq!(ed.win.doc.changed_count(), 0);
    assert_eq!(journal_files(&row), whole);
    gate.open();
    landed(&mut ed);
    ed.win.place(0, Pane::Hex);
    ed.typed("12");
    assert_eq!(ed.win.doc.byte(0), Some(0x12));
}

/// 07 §3: Cmd/Ctrl+R while restored bytes land waits for them — a version of another size
/// would leave a byte that never lands.
#[test]
fn a_reload_waits_while_restored_bytes_land() {
    let (mut ed, _gate, (row, whole)) = landing();
    ed.key(Key::R, command(false));
    assert!(ed.win.reloading.is_none(), "reloading");
    assert_eq!(
        ed.win.status.text,
        "not reloaded: your edits are still being put back"
    );
    assert_eq!(journal_files(&row), whole);
}

/// 07 §3: Save As… while restored bytes land waits for them, as Save does.
#[test]
fn save_as_waits_while_restored_bytes_land() {
    let (mut ed, _gate, (row, whole)) = landing();
    ed.win.open_save_as(false);
    assert!(ed.win.save_as.is_none(), "the modal opened");
    assert_eq!(ed.win.status.text, PUTTING_BACK);
    assert_eq!(journal_files(&row), whole);
}

/// 07 §3: while one Restore's bytes land, Load as edits waits — its bytes would join the same
/// queue and be counted as the Restore's.
#[test]
fn load_waits_while_restored_bytes_land() {
    let mut ed = ed(&body());
    ed.goto(0x50);
    ed.typed("EE");
    ed.save();
    assert!(
        ed.win.status.text.starts_with("saved "),
        "{}",
        ed.win.status.text
    );
    let cache = ed.tmp.path().join("cache");
    let (row, whole) = left_journal(&cache, "host", &ed.remote, HELD, true);
    let _gate = window_held(&mut ed, FROM);
    let undo = ed.undo_files();
    assert_eq!(undo.len(), 1, "{undo:?}");
    let kept = std::fs::read(&undo[0]).unwrap();
    restore(&mut ed, &row);
    assert_eq!(ed.win.state_patches.len(), 2);
    ed.press_row("bytes replaced by the save", RowAction::Load);
    assert_eq!(ed.win.status.text, PUTTING_BACK);
    assert_eq!(ed.win.state_patches.len(), 2, "queued with the Restore's");
    assert_eq!(std::fs::read(&undo[0]).unwrap(), kept);
    assert_eq!(journal_files(&row), whole);
}

/// 07 §3: closing while restored bytes land, by the close prompt's Discard or by a host's
/// (the browser's switch: `Window::discard`), gives the journal back exactly as it was — the
/// journal is the window's only once every byte is in. With a record and without; the prompt
/// says where it stays, and the next open offers it again.
#[test]
fn discard_while_restored_bytes_land_gives_the_journal_back_whole() {
    for record in [true, false] {
        for prompt in [true, false] {
            let tag = format!("record={record} prompt={prompt}");
            let (mut ed, gate, rows) = rows_left(&[HELD], record);
            let (row, whole) = rows[0].clone();
            restore(&mut ed, &row);
            assert_eq!(ed.win.state_patches.len(), 2, "{tag}: none has landed");
            if prompt {
                assert!(!ed.win.close_requested(), "{tag}: closing asks");
                ed.frames(2);
                let line = format!(
                    "the restore's journal stays on disk at {} for the next open",
                    tilde(&row)
                );
                assert!(shown_wrapped(&ed.drv, &line), "{tag}: {line}");
                ed.drv.click_text(&mut ed.win, "[ Discard ]");
                assert!(ed.win.discard && ed.win.close_ok, "{tag}");
            } else {
                crate::gui::Window::discard(&mut ed.win);
            }
            assert_eq!(ed.win.state_patches.len(), 2, "{tag}: none has landed");
            let win = std::mem::replace(
                &mut ed.win,
                window_on(ed.tmp.path(), &ed.remote, Side::Local, None, &ed.moved).1,
            );
            gate.open();
            drop(win);
            assert_eq!(journal_files(&row), whole, "{tag}");
            ed.reopen();
            let rows = ed.rows();
            assert!(
                rows.iter().any(|l| l.contains("(2 bytes changed)")),
                "{tag}: {rows:?}"
            );
        }
    }
}

/// A byte queued past the end of the file (none can be: a reload waits while bytes land, and
/// a Restore's are checked first) is not put in and says so — the queue never waits on it.
#[test]
fn a_queued_byte_past_the_end_is_not_put_in() {
    let mut ed = ed(&body());
    let size = ed.win.doc.size();
    ed.win.state_patches.push_back((size + 1, 0xAA));
    ed.drv.until(&mut ed.win, 5, |w| w.state_patches.is_empty());
    ed.frames(2);
    assert_eq!(
        ed.win.status.text,
        "past the end of the file; 1 byte not put in"
    );
}

/// 07 §3 (bound 0 here: no byte goes in): two Restores in one window, neither able to put a
/// byte in, give both journals back whole; a line under the grid names each.
#[test]
fn two_restores_that_put_nothing_in_give_both_journals_back() {
    let other: &[(u64, u8)] = &[(0x2000, 0x11), (0x2001, 0x22)];
    let (mut ed, gate, rows) = rows_left(&[AB_CD, other], true);
    gate.open();
    ed.win.doc.set_edit_cap(0);
    for (row, whole) in &rows {
        restore(&mut ed, row);
        landed(&mut ed);
        assert!(
            ed.win.status.text.ends_with(
                "2 bytes not put in — the restore's journal stays on disk for the next open"
            ),
            "{}",
            ed.win.status.text
        );
        assert_eq!(journal_files(row), *whole);
    }
    assert_eq!(ed.win.doc.changed_count(), 0);
    for (row, whole) in &rows {
        assert_eq!(journal_files(row), *whole);
        let notice = given_back("2 bytes", row);
        assert!(shown_wrapped(&ed.drv, &notice), "{notice}");
    }
}

/// 07 §11 (bound 1 here): Load as edits past the bound puts in what fits and says how many
/// bytes were not put in; its undo file stays exactly as it was.
#[test]
fn load_as_edits_past_the_bound_keeps_its_undo_file() {
    let mut ed = ed(&body());
    ed.goto(0x1000);
    ed.typed("AB");
    ed.goto(0x30000);
    ed.typed("CD");
    ed.save();
    assert!(
        ed.win.status.text.starts_with("saved "),
        "{}",
        ed.win.status.text
    );
    ed.reopen();
    let undo = ed.undo_files();
    assert_eq!(undo.len(), 1, "{undo:?}");
    let kept = std::fs::read(&undo[0]).unwrap();
    ed.win.doc.set_edit_cap(1);
    ed.press_row("bytes replaced by the save", RowAction::Load);
    landed(&mut ed);
    assert_eq!(
        ed.win.status.text,
        "too many changes for one save; 1 byte not put in"
    );
    assert_eq!(ed.win.doc.changed_count(), 1);
    assert_eq!(std::fs::read(&undo[0]).unwrap(), kept);
}

/// 07 §3: a first generation of the window's own on its way (held at its gate) when Restore is
/// pressed, its edit undone and no journal of its own yet: Restore waits for it — taken over at
/// once, the journal would get that generation, the window's own edits written over the row's —
/// and goes ahead once it is in.
#[test]
fn a_restore_waits_for_a_first_generation_on_its_way() {
    let mut ed = ed(&body());
    ed.typed("AB");
    ed.kept();
    let row = ed.journals().pop().unwrap();
    ed.reopen();
    let whole = journal_files(&row);
    let gate = Arc::new(AtomicBool::new(true));
    // Let go if the test fails first: the window's end waits for the write.
    let _open = Opens(gate.clone());
    ed.win.generation_gate = Some(gate.clone());
    ed.win.place(0x10, Pane::Hex);
    ed.typed("CD");
    ed.drv.until(&mut ed.win, 60, |w| w.writing.is_some());
    assert!(ed.win.journal_dir.is_none(), "its first generation");
    ed.key(Key::Z, command(false));
    assert_eq!(ed.win.doc.changed_count(), 0, "undone");
    let rows = ed.rows();
    ed.press_row("unsaved edits", RowAction::Restore);
    assert_eq!(
        ed.win.status.text,
        "not restored: this window's journal is still being written — Restore again in a \
         moment"
    );
    assert_eq!(ed.rows(), rows, "the row went");
    gate.store(false, Ordering::SeqCst);
    ed.drv.until(&mut ed.win, 60, |w| w.writing.is_none());
    ed.kept();
    assert_eq!(journal_files(&row), whole, "the row's journal changed");
    ed.press_row("unsaved edits", RowAction::Restore);
    ed.ready();
    assert_eq!(ed.win.doc.byte(0), Some(0xAB), "restored");
    ed.kept();
    assert_eq!(ed.journals(), std::slice::from_ref(&row));
    assert_eq!(kept_in(&row).0, ["0x0: AB was 00"]);
}
