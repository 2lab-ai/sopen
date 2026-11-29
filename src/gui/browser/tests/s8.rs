//! ED-recover (`.prd/12-editor.md` §9.5, 07 §3): F4 on a file whose journal an earlier session
//! left brings up the recovery row over the editor — Restore · Later · Discard, the journal's date
//! and size — and ES-3's journal rows that need the screen, through the browser's own window
//! with real egui events. A kill is the editor's session dropped without closing it, as the
//! model's tests drop theirs: the journal stays as its last kept generation left it.

use super::*;
use crate::gui::cells;
use crate::gui::edit::Exit as Leaving;
use crate::gui::testkit::command;
use std::time::{Duration, Instant};

/// Passes past the 150 ms commit.
const REST: usize = 12;

const NOTES: &[u8] = b"plain notes\n";

impl Fx {
    /// F4 on `name`, and the editor open and drawn.
    fn rc_open(&mut self, name: &str) {
        self.select(name);
        self.drv.idle(&mut self.b, REST);
        self.settle();
        self.key(Key::F4);
        self.drv
            .until(&mut self.b, 20, |b| b.editing.is_some() && b.ready());
        self.drv.idle(&mut self.b, 2);
        assert!(self.b.editing.is_some(), "{name}: {}", self.b.status.text);
    }

    fn rc(&self) -> &editing::Editing {
        self.b.editing.as_ref().expect("the editor is open")
    }

    /// The document's bytes.
    fn rc_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.rc().view.editor().buffer().write_to(&mut out).unwrap();
        out
    }

    fn rc_saved(&self) -> bool {
        self.rc().view.editor().buffer().is_saved()
    }

    /// The screen as the terminal lays it, one string.
    fn rc_screen(&self) -> String {
        let layers = cells::layers(&self.drv.ctx);
        let grid = Grid::over(self.drv.ctx.content_rect());
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, grid.cols, grid.rows);
        (0..grid.rows)
            .map(|y| cells::row_text(&screen.buf, y).0)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The editor's status row.
    fn rc_said(&self) -> String {
        let layers = cells::layers(&self.drv.ctx);
        let grid = Grid::over(self.drv.ctx.content_rect());
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, grid.cols, grid.rows);
        cells::row_text(&screen.buf, grid.rows - 2).0
    }

    /// Until the journal says kept: the edits so far are its last generation.
    fn rc_kept(&mut self) {
        let t0 = Instant::now();
        loop {
            let e = self.b.editing.as_mut().expect("the editor is open");
            let session = e.session.as_mut().expect("a session");
            match session.keep(e.view.editor()) {
                crate::journal::Keep::Kept => return,
                crate::journal::Keep::Keeping if t0.elapsed() < Duration::from_secs(30) => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                other => panic!("{other:?}"),
            }
        }
    }

    /// The process killed: the session goes without closing (its journal stays), then the
    /// editor's screen, so the browser lists again.
    fn rc_kill(&mut self) {
        let ctx = self.drv.ctx.clone();
        drop(self.b.editing.as_mut().and_then(|e| e.session.take()));
        self.b.close_editor(&ctx, Leaving::Switch);
        self.drv.idle(&mut self.b, 2);
    }

    fn rc_path(&self, name: &str) -> String {
        format!("{}/{name}", self.root)
    }

    /// The journals of `name` on disk (a host's when the browser poses as one).
    fn rc_journals(&self, name: &str) -> Vec<PathBuf> {
        let host = crate::cache::host_key(self.b.label.as_deref());
        crate::journal::this_files_journals(&self.cache, &host, &self.rc_path(name))
    }

    /// The recovery row is up over the editor.
    fn rc_row_up(&self) -> bool {
        let screen = self.rc_screen();
        screen.contains("[ Later ]") && screen.contains("[ Discard ]")
    }

    /// Passes until what the row chose — Restore or Discard, on the editor's worker — has ended,
    /// and what it set off: the browser ready again.
    fn rc_quiet(&mut self) {
        self.settle();
        self.drv.idle(&mut self.b, 2);
    }
}

/// A journal's size on the local disk: every file in it.
fn size_of(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.metadata().unwrap().len())
        .sum()
}

/// Typed, kept, then one character more that no generation holds, and the kill.
fn killed_while_typing(fx: &mut Fx, name: &str) -> PathBuf {
    fx.rc_open(name);
    fx.typed("한글 ");
    fx.rc_kept();
    // One pass: no generation is due in it, so `x` is in none.
    fx.drv
        .frame(&mut fx.b, vec![Event::Text("x".into())], Modifiers::NONE);
    fx.rc_kill();
    let journals = fx.rc_journals(name);
    assert_eq!(journals.len(), 1, "the kill left its journal");
    journals[0].clone()
}

/// ES-3: kill while typing → the next F4 offers Restore · Later · Discard over the file as it
/// is, with the journal's date and size; Restore (← then Enter, E6's keyboard on Later first) →
/// the edits up to the last kept generation, byte for byte, unsaved, the journal taken over.
#[test]
fn es3_kill_while_typing_f4_offers_the_row_and_restore_is_byte_for_byte() {
    let mut fx = fixture();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    let size = size_of(&dir);
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(screen.contains("[ Restore ]"), "{screen}");
    assert!(fx.rc_row_up(), "{screen}");
    assert!(screen.contains("unsaved edits from "), "{screen}");
    assert!(screen.contains(" UTC "), "the date: {screen}");
    assert!(screen.contains(&crate::human(size)), "the size: {screen}");
    assert_eq!(fx.rc_bytes(), NOTES, "behind the row: the file as it is");
    assert!(fx.rc().view.asking(), "the row holds the keys");
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!fx.rc_row_up(), "{}", fx.rc_screen());
    assert_eq!(fx.rc_bytes(), "한글 plain notes\n".as_bytes());
    assert!(!fx.rc_saved(), "the edits stay unsaved");
    assert_eq!(
        fx.rc().session.as_ref().and_then(|s| s.journal_dir()),
        Some(dir.as_path()),
        "the session took the journal over"
    );
    // A key now reaches the editor, at the caret the row left (the journal keeps none).
    fx.typed("y");
    assert_eq!(fx.rc_bytes(), "y한글 plain notes\n".as_bytes());
}

/// ES-3: Save, Undo past it, kill, Restore → the buffer as it was before the kill, unsaved
/// against the saved file; F2 then writes it.
#[test]
fn es3_undo_past_a_save_then_kill_and_restore() {
    let mut fx = fixture();
    let path = fx.rc_path("notes.txt");
    fx.rc_open("notes.txt");
    fx.typed("A");
    fx.rc_kept();
    fx.key(Key::F2);
    fx.rc_quiet();
    assert_eq!(std::fs::read(&path).unwrap(), b"Aplain notes\n");
    fx.drv.frame(
        &mut fx.b,
        vec![press(Key::Z, command(false))],
        Modifiers::NONE,
    );
    fx.drv.idle(&mut fx.b, 1);
    assert_eq!(fx.rc_bytes(), NOTES, "undone past the save");
    assert!(!fx.rc_saved());
    fx.rc_kept();
    fx.rc_kill();
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert_eq!(fx.rc_bytes(), NOTES);
    assert!(!fx.rc_saved(), "unsaved against the saved file");
    assert!(
        !fx.rc_said().contains("changed since"),
        "the file is the saved one: {}",
        fx.rc_said()
    );
    fx.key(Key::F2);
    fx.rc_quiet();
    assert_eq!(std::fs::read(&path).unwrap(), NOTES, "{}", fx.rc_said());
    assert!(fx.rc_saved());
}

/// ES-3: edit, kill, replace the file, F4 → Restore rebuilds from the journal with the `changed
/// since` line; F2 → the conflict dialog, Overwrite in it.
#[test]
fn es3_a_replaced_file_restores_from_the_journal_and_save_asks() {
    let mut fx = fixture();
    let path = fx.rc_path("notes.txt");
    fx.rc_open("notes.txt");
    fx.typed("A");
    fx.rc_kept();
    fx.rc_kill();
    std::fs::write(&path, b"replaced meanwhile\n").unwrap();
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    assert_eq!(fx.rc_bytes(), b"replaced meanwhile\n", "behind the row");
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert_eq!(fx.rc_bytes(), b"Aplain notes\n", "rebuilt from the journal");
    assert!(
        fx.rc_said().contains("changed since these edits were made"),
        "{}",
        fx.rc_said()
    );
    fx.key(Key::F2);
    fx.rc_quiet();
    assert_eq!(std::fs::read(&path).unwrap(), b"replaced meanwhile\n");
    assert!(fx.rc().view.asking(), "the conflict dialog");
    assert!(
        fx.rc_screen().contains("[ Overwrite ]"),
        "{}",
        fx.rc_screen()
    );
}

/// ES-3: the same with the file deleted (the list not read again, so F4 still reaches it) →
/// the row says it cannot be read now; Restore rebuilds from the journal alone; F2 → the
/// conflict dialog without Overwrite (Save As… there), and the menu's Save copy writes the edits
/// beside it.
#[test]
fn es3_a_deleted_file_restores_and_save_offers_save_as_and_save_copy() {
    let mut fx = fixture();
    let path = fx.rc_path("notes.txt");
    fx.rc_open("notes.txt");
    fx.typed("A");
    fx.rc_kept();
    fx.rc_kill();
    std::fs::remove_file(&path).unwrap();
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "{screen}: {}", fx.b.status.text);
    assert!(screen.contains("cannot be read now"), "{screen}");
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert_eq!(fx.rc_bytes(), b"Aplain notes\n");
    assert!(
        fx.rc_said().contains("changed since these edits were made"),
        "{}",
        fx.rc_said()
    );
    fx.key(Key::F2);
    fx.rc_quiet();
    assert!(fx.rc().view.asking(), "the conflict dialog");
    let screen = fx.rc_screen();
    assert!(!screen.contains("[ Overwrite ]"), "{screen}");
    assert!(screen.contains("[ Save As… ]"), "{screen}");
    assert!(!Path::new(&path).exists(), "nothing written over it");
    // Cancel, then File → Save copy.
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 1);
    fx.key(Key::F10);
    fx.key(Key::F);
    fx.key(Key::C);
    fx.rc_quiet();
    let copy = fx.rc_path("notes.edited.txt");
    assert_eq!(
        std::fs::read(&copy).ok(),
        Some(b"Aplain notes\n".to_vec()),
        "{}",
        fx.rc_said()
    );
}

/// ES-3: the row comes up with the keyboard on Later (E6): Enter keeps the journal and the
/// editor has the file as it is; nothing else removes the journal — an edit undone and the
/// editor left, the window dropped — and the next F4 offers it again.
#[test]
fn es3_later_keeps_it_and_the_next_f4_offers_it_again() {
    let mut fx = fixture();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!fx.rc_row_up(), "{}", fx.rc_screen());
    assert_eq!(fx.rc_bytes(), NOTES, "the file as it is now");
    assert!(dir.exists(), "Later keeps it");
    // An edit of this session, undone, and the editor left: its own journal goes, not that one.
    fx.typed("y");
    fx.rc_kept();
    fx.drv.frame(
        &mut fx.b,
        vec![press(Key::Z, command(false))],
        Modifiers::NONE,
    );
    fx.drv.idle(&mut fx.b, 1);
    assert!(fx.rc_saved());
    fx.key(Key::Escape);
    fx.settle();
    assert!(fx.b.editing.is_none());
    assert!(dir.exists(), "nothing else removes it");
    assert_eq!(fx.rc_journals("notes.txt"), std::slice::from_ref(&dir));
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "offered again: {}", fx.rc_screen());
    let Fx { b, _tmp, .. } = fx;
    drop(b);
    assert!(dir.exists(), "the window gone, it stays");
}

/// E6: Esc is Later — the row goes, the journal stays, the editor has the file as it is, and
/// the Esc reaches neither the editor nor the binding (the editor stays open).
#[test]
fn esc_on_the_row_is_later() {
    let mut fx = fixture();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_some(), "the Esc was the row's");
    assert!(!fx.rc_row_up(), "{}", fx.rc_screen());
    assert_eq!(fx.rc_bytes(), NOTES);
    assert!(dir.exists());
    // A letter while the row is up answers nothing and types nothing.
    fx.key(Key::Escape);
    fx.settle();
    fx.rc_open("notes.txt");
    fx.typed("q");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    assert_eq!(fx.rc_bytes(), NOTES, "no key reaches the editor");
}

/// ES-3 / 07 §3: Discard (→ then Enter) removes the journal, after the owner chose it; the editor
/// has the file as it is, and the next F4 offers nothing.
#[test]
fn es3_discard_removes_it() {
    let mut fx = fixture();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    assert!(dir.exists(), "not before the owner chose");
    fx.key(Key::ArrowRight);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!fx.rc_row_up(), "{}", fx.rc_screen());
    assert!(!dir.exists(), "Discard removed it");
    assert_eq!(fx.rc_bytes(), NOTES);
    fx.key(Key::Escape);
    fx.settle();
    fx.rc_open("notes.txt");
    assert!(!fx.rc_row_up(), "{}", fx.rc_screen());
}

/// ES-3: edit, Save, a clean re-read (E30) whose new original (`k = 2`) is durable, killed before
/// any generation names it → the journal's generation names `k = 1`, whose original was replaced:
/// the row shows it refused, with what to do, and no Restore; Later keeps it (offered again, still
/// refused), and only Discard, chosen, removes it.
#[test]
fn es3_a_refused_journal_is_shown_never_applied_and_kept() {
    let mut fx = fixture();
    let path = fx.rc_path("notes.txt");
    fx.rc_open("notes.txt");
    fx.typed("A");
    fx.rc_kept();
    fx.key(Key::F2);
    fx.rc_quiet();
    assert!(fx.rc_saved());
    let dir = fx
        .rc()
        .session
        .as_ref()
        .unwrap()
        .journal_dir()
        .unwrap()
        .to_path_buf();
    // Another writer's change; the clean editor reads it again at once (§9.4), its original
    // written on a worker.
    std::fs::write(&path, b"checked out\n").unwrap();
    let ctx = fx.drv.ctx.clone();
    let root = fx.root.clone();
    fx.b.editor_looks(&ctx, &root, false);
    // On the editor's worker (ED-progress).
    fx.rc_quiet();
    assert_eq!(fx.rc_bytes(), b"checked out\n", "{}", fx.rc_said());
    let t0 = Instant::now();
    while std::fs::read(dir.join("original")).ok().as_deref() != Some(b"checked out\n") {
        assert!(t0.elapsed() < Duration::from_secs(30), "the new original");
        std::thread::sleep(Duration::from_millis(2));
    }
    fx.rc_kill();
    assert!(dir.exists());
    for _ in 0..2 {
        fx.rc_open("notes.txt");
        let screen = fx.rc_screen();
        assert!(fx.rc_row_up(), "{screen}");
        assert!(!screen.contains("[ Restore ]"), "never applied: {screen}");
        assert!(screen.contains("replaced by a later read"), "{screen}");
        assert!(screen.contains("Later keeps it"), "what to do: {screen}");
        assert_eq!(fx.rc_bytes(), b"checked out\n");
        // Enter: Later.
        fx.key(Key::Enter);
        fx.rc_quiet();
        assert!(!fx.rc_row_up());
        assert!(dir.exists(), "kept");
        fx.key(Key::Escape);
        fx.settle();
    }
    fx.rc_open("notes.txt");
    fx.key(Key::ArrowRight);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!dir.exists(), "Discard, chosen, removes it");
}

/// A journal none of whose generations can be read (07 §3: corrupt) is shown refused and kept.
#[test]
fn a_corrupt_journal_is_shown_and_kept() {
    let mut fx = fixture();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("gen-") {
            std::fs::write(e.path(), b"not a generation").unwrap();
        }
    }
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "{screen}");
    assert!(!screen.contains("[ Restore ]"), "{screen}");
    assert!(screen.contains("not restored"), "{screen}");
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(dir.exists(), "never silently deleted");
}

/// ES-3's "nothing else removes it": a journal whose last generation is the file as last saved
/// (Save, then the kill) is offered too, saying so — not removed unasked; Discard removes it.
#[test]
fn a_journal_at_its_saved_state_is_offered_saying_so() {
    let mut fx = fixture();
    fx.rc_open("notes.txt");
    fx.typed("A");
    fx.rc_kept();
    fx.key(Key::F2);
    fx.rc_quiet();
    assert!(fx.rc_saved(), "{}", fx.rc_said());
    let dir = (fx.rc().session.as_ref())
        .and_then(|s| s.journal_dir())
        .map(Path::to_path_buf)
        .expect("the journal");
    fx.rc_kill();
    assert!(dir.exists());
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "{screen}");
    assert!(screen.contains("the file as last saved"), "{screen}");
    assert!(dir.exists(), "not before the owner chose");
    fx.key(Key::ArrowRight);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!dir.exists(), "Discard removed it");
}

/// Two journals of one file (Later, then another session killed): the row offers one, says one
/// more is kept, and Later brings up the other's row; both stay.
#[test]
fn two_journals_are_offered_one_after_the_other() {
    let mut fx = fixture();
    let first = killed_while_typing(&mut fx, "notes.txt");
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up());
    fx.key(Key::Enter);
    fx.rc_quiet();
    fx.typed("B");
    fx.rc_kept();
    fx.rc_kill();
    let both = fx.rc_journals("notes.txt");
    assert_eq!(both.len(), 2, "{both:?}");
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "{screen}");
    assert!(screen.contains("1 more kept"), "{screen}");
    fx.key(Key::Enter);
    fx.rc_quiet();
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "the other's row: {screen}");
    assert!(!screen.contains("more kept"), "{screen}");
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!fx.rc_row_up());
    assert_eq!(fx.rc_bytes(), NOTES);
    assert!(first.exists() && both.iter().all(|d| d.exists()));
}

/// A remote file (the browser posing as host `box`): its journal is the host's, offered at F4,
/// and Restore brings the edits back byte for byte.
#[test]
fn es3_a_remote_file_restores_from_its_journal() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    let dir = killed_while_typing(&mut fx, "notes.txt");
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert_eq!(fx.rc_bytes(), "한글 plain notes\n".as_bytes());
    assert_eq!(
        fx.rc().session.as_ref().and_then(|s| s.journal_dir()),
        Some(dir.as_path())
    );
    fx.key(Key::F2);
    fx.rc_quiet();
    let path = fx.rc_path("notes.txt");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        "한글 plain notes\n".as_bytes()
    );
}

/// ED-progress (12 §9.5): Restore over a remote file whose whole read the server holds (its
/// size and time are the journal's, so Restore hashes it) runs on the editor's worker — the
/// window's passes go on and the row stays up, inert (Enter answers nothing), saying where it
/// is and that Esc stops it. Esc during the hash stops it before anything changed: the row
/// offered again with its buttons, the journal byte for byte as it was. Restore again, not held,
/// brings the edits back.
#[test]
fn ep5_esc_stops_a_held_restore_hash_and_the_journal_is_as_it_was() {
    use super::s7::{ep_until, odd_fs, Odd};
    let (connect, odd) = odd_fs("notes.txt", Odd::Held);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.drv.resize(1600.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.settle();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    let before = journal_files(&dir);
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    odd.armed.store(true, Ordering::Relaxed);
    odd.held.store(true, Ordering::Relaxed);
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Restore's pass waited for the held read"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "Restore hashes the file over the editor's Origin, held"
    );
    for _ in 0..10 {
        fx.drv.idle(&mut fx.b, 1);
    }
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "the row stays: {screen}");
    assert!(
        screen.contains("restoring — checking the file") && screen.contains("Esc stops it"),
        "{screen}"
    );
    assert!(fx.rc().view.asking(), "the row holds the keys");
    fx.key(Key::Enter);
    fx.drv.idle(&mut fx.b, 2);
    assert!(
        fx.rc_screen().contains("restoring — "),
        "inert: Enter answers nothing"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    // The read goes on to its next chunk, where it stops.
    odd.held.store(false, Ordering::Relaxed);
    fx.rc_quiet();
    let screen = fx.rc_screen();
    assert!(
        fx.rc_row_up() && screen.contains("[ Restore ]"),
        "offered again: {screen}"
    );
    let said = fx.rc_said();
    assert!(
        said.contains("stopped: nothing was changed; the edits stay at"),
        "{said}"
    );
    assert_eq!(fx.rc_bytes(), NOTES, "nothing restored");
    assert_eq!(journal_files(&dir), before, "the journal byte for byte");
    assert!(!odd.gave_up.load(Ordering::Relaxed));
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!fx.rc_row_up(), "{}", fx.rc_screen());
    assert_eq!(fx.rc_bytes(), "한글 plain notes\n".as_bytes());
    assert_eq!(
        fx.rc().session.as_ref().and_then(|s| s.journal_dir()),
        Some(dir.as_path()),
        "the session took the journal over"
    );
}

/// ED-progress (12 §9.5): Discard of a journal whose Save was cut off reconciles it from fresh
/// reads first; Esc during those reads (the server holding them) stops it before anything
/// changed — the row offered again, the journal byte for byte, the cut-off Save's temp and link
/// still beside the file.
#[test]
fn ep18_esc_stops_a_discard_while_it_reconciles() {
    use super::s7::{ep_until, odd_fs, Odd, HOLD_LINKS, HOLD_READS};
    let (connect, odd) = odd_fs("notes.txt", Odd::Held);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.drv.resize(1600.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.settle();
    let path = fx.rc_path("notes.txt");
    crate::edit::file::tests::cut_off_remote_save(Path::new(&path), &fx.cache, "box");
    let beside = |fx: &Fx| -> Vec<String> {
        let mut out: Vec<String> = (std::fs::read_dir(&fx.root).unwrap().flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".sopen-"))
            .collect();
        out.sort();
        out
    };
    let left = beside(&fx);
    assert_eq!(left.len(), 2, "the cut-off Save's temp and link: {left:?}");
    let dir = fx.rc_journals("notes.txt").remove(0);
    let before = journal_files(&dir);
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(
        fx.rc_row_up() && screen.contains("a save of these edits was cut off"),
        "{screen}"
    );
    odd.what.store(HOLD_READS | HOLD_LINKS, Ordering::SeqCst);
    odd.armed.store(true, Ordering::Relaxed);
    odd.held.store(true, Ordering::Relaxed);
    fx.key(Key::ArrowRight);
    fx.key(Key::Enter);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "Discard's reconcile reads, held"
    );
    fx.drv.idle(&mut fx.b, 3);
    let screen = fx.rc_screen();
    assert!(
        screen.contains("discarding — ") && screen.contains("Esc stops it"),
        "{screen}"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    odd.held.store(false, Ordering::Relaxed);
    fx.rc_quiet();
    let screen = fx.rc_screen();
    assert!(
        fx.rc_row_up() && screen.contains("[ Discard ]"),
        "offered again: {screen}"
    );
    let said = fx.rc_said();
    assert!(
        said.contains("stopped: nothing was changed; the edits stay at"),
        "{said}"
    );
    assert_eq!(journal_files(&dir), before, "the journal byte for byte");
    assert_eq!(beside(&fx), left, "the temp and the link as they were");
}

/// A journal's files and their bytes, by name.
fn journal_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = (std::fs::read_dir(dir).unwrap().flatten())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(e.path()).unwrap())
        })
        .collect();
    all.sort();
    all
}

/// ED-progress (12 §9.5): Esc on the recovery row while its Restore's connection is still being
/// made (the editor's `Origin` connects at its first use, E14) stops it there, nothing changed —
/// the row offered again with its buttons, the journal as it was, the line saying so; Restore
/// pressed again then goes.
#[test]
fn ep7_esc_stops_a_restore_while_it_connects() {
    use super::s7::{ep_until, odd_fs, Odd};
    let (connect, odd) = odd_fs("notes.txt", Odd::Held);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.drv.resize(1600.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.settle();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    let before = journal_files(&dir);
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    odd.armed.store(true, Ordering::Relaxed);
    odd.connects_held.store(true, Ordering::Relaxed);
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Restore's pass waited for the held connect"
    );
    assert!(
        ep_until(&mut fx, |_| odd.connect_holds.load(Ordering::Relaxed) > 0),
        "Restore's first use connects the editor's Origin, held"
    );
    fx.drv.idle(&mut fx.b, 2);
    let screen = fx.rc_screen();
    assert!(
        screen.contains("restoring — connecting… · Esc stops it"),
        "{screen}"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    odd.connects_held.store(false, Ordering::Relaxed);
    fx.rc_quiet();
    let screen = fx.rc_screen();
    assert!(
        fx.rc_row_up() && screen.contains("[ Restore ]"),
        "offered again: {screen}"
    );
    let said = fx.rc_said();
    assert!(
        said.contains("stopped: nothing was changed; the edits stay at"),
        "{said}"
    );
    assert_eq!(fx.rc_bytes(), NOTES, "nothing restored");
    assert_eq!(journal_files(&dir), before, "the journal as it was");
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!fx.rc_row_up(), "{}", fx.rc_screen());
    assert_eq!(fx.rc_bytes(), "한글 plain notes\n".as_bytes());
}

/// The row comes up through a v4 switch's editor too (10 §7.4): the state's file opened as F4
/// opens it.
#[test]
fn the_row_comes_up_through_the_switchs_editor() {
    let mut fx = fixture();
    let _dir = killed_while_typing(&mut fx, "notes.txt");
    let state = format!(r#"{{"file":{:?}}}"#, fx.rc_path("notes.txt"));
    let part: switch_state::EditorState = serde_json::from_str(&state).unwrap();
    let ctx = fx.drv.ctx.clone();
    fx.b.give_editor(&ctx, part);
    fx.drv
        .until(&mut fx.b, 20, |b| b.editing.is_some() && b.ready());
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
}

/// The file gone and nothing read: Later (and Discard) close the editor as Esc does — nothing
/// was behind the row — the read's error and what became of the journal on the status row;
/// Later keeps it, Discard removes it.
#[test]
fn a_deleted_file_later_or_discard_closes_the_editor() {
    for discard in [false, true] {
        let mut fx = fixture();
        let dir = killed_while_typing(&mut fx, "notes.txt");
        std::fs::remove_file(fx.rc_path("notes.txt")).unwrap();
        fx.rc_open("notes.txt");
        assert!(fx.rc_row_up(), "{}", fx.rc_screen());
        assert!(fx.rc_bytes().is_empty(), "nothing behind the row");
        if discard {
            fx.key(Key::ArrowRight);
        }
        fx.key(Key::Enter);
        fx.rc_quiet();
        assert!(fx.b.editing.is_none(), "{discard}: closed");
        let said = fx.b.status.text.clone();
        assert!(fx.b.status.error, "{said}");
        assert!(said.contains("notes.txt"), "the read's error: {said}");
        match discard {
            false => assert!(said.contains("stay kept") && dir.exists(), "{said}"),
            true => assert!(said.contains("deleted") && !dir.exists(), "{said}"),
        }
    }
}

/// L1: F4 in a viewer on a file gone since, its journal kept: Later (and Discard) give the
/// viewer F4 was pressed in back — as a read that fails does — opening nothing, and the line about
/// the journal stays on the status row.
#[test]
fn a_failed_read_from_a_viewer_gives_the_viewer_back() {
    for discard in [false, true] {
        let mut fx = fixture();
        let dir = killed_while_typing(&mut fx, "notes.txt");
        fx.open("notes.txt");
        std::fs::remove_file(fx.rc_path("notes.txt")).unwrap();
        fx.key(Key::F4);
        fx.drv
            .until(&mut fx.b, 20, |b| b.editing.is_some() && b.ready());
        fx.drv.idle(&mut fx.b, 2);
        assert!(fx.rc_row_up(), "{}", fx.rc_screen());
        if discard {
            fx.key(Key::ArrowRight);
        }
        fx.key(Key::Enter);
        fx.rc_quiet();
        fx.settle();
        assert!(fx.b.editing.is_none(), "{discard}: closed");
        assert_eq!(
            fx.b.viewer.as_ref().map(|v| v.abs.clone()),
            Some(fx.rc_path("notes.txt")),
            "{discard}: the viewer F4 was pressed in is back"
        );
        assert!(fx.b.opening.is_none(), "{discard}: nothing opened");
        let said = fx.b.status.text.clone();
        match discard {
            false => assert!(said.contains("stay kept") && dir.exists(), "{said}"),
            true => assert!(said.contains("deleted") && !dir.exists(), "{said}"),
        }
    }
}

/// Item 5: F4 while a viewer's prompt was up opens the editor once that viewer has closed, from
/// a viewer but with nothing parked behind it. The read failing over a kept journal, Later (and
/// Discard) open nothing — no viewer on the file that could not be read — and the line about the
/// journal stays on the status row (§9.5).
#[test]
fn a_failed_read_with_nothing_behind_opens_nothing() {
    for discard in [false, true] {
        let mut fx = fixture();
        let dir = killed_while_typing(&mut fx, "notes.txt");
        let path = fx.rc_path("notes.txt");
        std::fs::remove_file(&path).unwrap();
        let ctx = fx.drv.ctx.clone();
        // As `viewer_ui` starts it once the viewer whose prompt was up has closed.
        let from = editing::From::Viewer;
        assert!(fx
            .b
            .start_editor(&ctx, path.clone(), "notes.txt".into(), from, None));
        fx.drv
            .until(&mut fx.b, 20, |b| b.editing.is_some() && b.ready());
        fx.drv.idle(&mut fx.b, 2);
        assert!(fx.rc_row_up(), "{}", fx.rc_screen());
        if discard {
            fx.key(Key::ArrowRight);
        }
        fx.key(Key::Enter);
        assert!(fx.b.opening.is_none(), "{discard}: nothing opened");
        fx.drv.idle(&mut fx.b, 2);
        fx.settle();
        assert!(fx.b.editing.is_none() && fx.b.viewer.is_none(), "{discard}");
        let said = fx.b.status.text.clone();
        match discard {
            false => assert!(said.contains("stay kept") && dir.exists(), "{said}"),
            true => assert!(said.contains("deleted") && !dir.exists(), "{said}"),
        }
    }
}

/// Item 7: the row's Discard settles a cut-off Save first (`file::discard`): the Save's own temp
/// beside the file goes with the journal — the row's note says so beforehand.
#[test]
fn discard_on_the_row_settles_a_cut_off_save() {
    let mut fx = fixture();
    let path = fx.rc_path("notes.txt");
    crate::edit::file::tests::cut_off_save(Path::new(&path), &fx.cache);
    let temps = |fx: &Fx| -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&fx.root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".sopen-"))
            .collect();
        out.sort();
        out
    };
    assert_eq!(temps(&fx).len(), 1, "the Save's temp");
    let dir = fx.rc_journals("notes.txt").remove(0);
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "{screen}");
    assert!(
        screen.contains("a save of these edits was cut off"),
        "{screen}"
    );
    fx.key(Key::ArrowRight);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert!(!dir.exists(), "the journal removed");
    assert_eq!(temps(&fx), Vec::<String>::new(), "nothing of the Save left");
}

/// L2: a journal that passed the listing's check but is refused when Restore is pressed (a chunk
/// torn meanwhile) is shown refused — never applied, the journal as it was.
#[test]
fn restore_refused_when_pressed_is_offered_again_refused() {
    let mut fx = fixture();
    let dir = killed_while_typing(&mut fx, "notes.txt");
    fx.rc_open("notes.txt");
    assert!(fx.rc_screen().contains("[ Restore ]"), "{}", fx.rc_screen());
    std::fs::write(dir.join("add-1"), b"torn").unwrap();
    let before: Vec<(String, Vec<u8>)> = {
        let mut all: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name, std::fs::read(e.path()).unwrap())
            })
            .collect();
        all.sort();
        all
    };
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "{screen}");
    assert!(!screen.contains("[ Restore ]"), "{screen}");
    assert!(screen.contains("add-1 is torn"), "{screen}");
    assert_eq!(fx.rc_bytes(), NOTES, "never applied");
    let mut after: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(e.path()).unwrap())
        })
        .collect();
    after.sort();
    assert_eq!(after, before, "the journal as it was");
}

/// L2: a remote file gone since its journal was kept: F4 brings the row over nothing, Restore
/// rebuilds from the journal, and Save then has no file to overwrite.
#[test]
fn a_failed_remote_read_with_a_journal_restores() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    let _dir = killed_while_typing(&mut fx, "notes.txt");
    std::fs::remove_file(fx.rc_path("notes.txt")).unwrap();
    fx.rc_open("notes.txt");
    let screen = fx.rc_screen();
    assert!(fx.rc_row_up(), "{screen}: {}", fx.b.status.text);
    assert!(screen.contains("cannot be read now"), "{screen}");
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.rc_quiet();
    assert_eq!(fx.rc_bytes(), "한글 plain notes\n".as_bytes());
    fx.key(Key::F2);
    fx.rc_quiet();
    assert!(fx.rc().view.asking(), "the conflict dialog");
    assert!(!fx.rc_screen().contains("[ Overwrite ]"));
}

/// L4: Esc while the row is up is the row's — Later — even with the column's Git tab holding the
/// keyboard and a git read the panel waits for: the read is not stopped by it.
#[test]
fn esc_answers_the_row_while_a_git_read_waits() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    let fx = &mut g.fx;
    let dir = killed_while_typing(fx, "a.txt");
    let state = format!(
        r#"{{"file":{:?},"tab":"git","focus":"column"}}"#,
        fx.rc_path("a.txt")
    );
    let part: switch_state::EditorState = serde_json::from_str(&state).unwrap();
    let ctx = fx.drv.ctx.clone();
    fx.b.give_editor(&ctx, part);
    fx.drv
        .until(&mut fx.b, 20, |b| b.editing.is_some() && b.ready());
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.rc_row_up(), "{}", fx.rc_screen());
    let i =
        fx.b.git_focused()
            .expect("the column's Git tab has the keyboard");
    let handle = Handle::new();
    let (_tx, rx) = mpsc::channel();
    fx.b.git.panels[i].reveal = Some(Pending {
        rx,
        handle: handle.clone(),
    });
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(!fx.rc_row_up(), "Esc was Later: {}", fx.rc_screen());
    assert!(!handle.is_stopped(), "the git read was not stopped by it");
    assert!(dir.exists());
    fx.b.git.panels[i].reveal = None;
}

/// L5: a remote host whose label is `local` — this machine's name in the cache — keeps its
/// journals apart: this machine's editor on the same path offers none of them, and the host's
/// own F4 still does.
#[test]
fn a_remote_host_named_local_keeps_its_own_journals() {
    let mut fx = fixture_with(Some("local"), local_connect(), None);
    let _dir = killed_while_typing(&mut fx, "notes.txt");
    // This machine's browser over the same folder and cache.
    fx.b.label = None;
    fx.rc_open("notes.txt");
    assert!(!fx.rc_row_up(), "not this machine's: {}", fx.rc_screen());
    fx.key(Key::Escape);
    fx.settle();
    fx.b.label = Some("local".to_string());
    fx.rc_open("notes.txt");
    assert!(fx.rc_row_up(), "the host's own: {}", fx.rc_screen());
}

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}
