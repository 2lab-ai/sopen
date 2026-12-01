//! ED-new (`.prd/12-editor.md` §11, §16, E47): the command line's start of a file that is not
//! there yet — `edit=NAME`, `exit=editor` and the new file's mark (`State::edit_new`) — opens the
//! editor on an empty buffer whose first Save creates the file, through the browser's own window
//! with real egui events: the open and Esc, Ctrl/⌘+S, the close prompt's Save, §9.4's look, the
//! switch to another machine, and a kill's journal at the next start.

use super::*;
use crate::gui::cells;
use crate::gui::edit::Exit as Leaving;
use crate::gui::testkit::{command, Driver};
use std::time::{Duration, Instant};

const NEW: &str = "new.txt";

impl Fx {
    /// The command line's start of `NEW`, not there yet (`main.rs`'s `file_start` with `new`).
    fn nw_start(&mut self) {
        let mut state = crate::gui::State::parse(&format!("edit={NEW};exit=editor")).unwrap();
        state.edit_new = true;
        self.b.scripted(&state);
        let root = self.root.clone();
        self.b.list(None, root, None, None);
        self.drv
            .until(&mut self.b, 20, |b| b.ed.reading.is_none() && b.ready());
        self.drv.idle(&mut self.b, 2);
    }

    fn nw_path(&self) -> String {
        format!("{}/{NEW}", self.root)
    }

    fn nw(&self) -> &editing::Editing {
        self.b.editing.as_ref().expect("the editor is open")
    }

    fn nw_absent(&self) -> bool {
        self.nw().session.as_ref().is_some_and(|s| s.absent())
    }

    fn nw_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.nw().view.editor().buffer().write_to(&mut out).unwrap();
        out
    }

    /// The editor's status row.
    fn nw_said(&self) -> String {
        let layers = cells::layers(&self.drv.ctx);
        let grid = Grid::over(self.drv.ctx.content_rect());
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, grid.cols, grid.rows);
        cells::row_text(&screen.buf, grid.rows - 2).0
    }

    fn nw_screen(&self) -> String {
        let layers = cells::layers(&self.drv.ctx);
        let grid = Grid::over(self.drv.ctx.content_rect());
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, grid.cols, grid.rows);
        (0..grid.rows)
            .map(|y| cells::row_text(&screen.buf, y).0)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Until what the editor's worker runs has ended.
    fn nw_quiet(&mut self) {
        self.settle();
        self.drv.idle(&mut self.b, 2);
    }

    /// The journals of `NEW` on disk.
    fn nw_journals(&self) -> Vec<PathBuf> {
        crate::journal::this_files_journals(&self.cache, "local", &self.nw_path())
    }

    /// A §9.4 look: `FilesChanged` for the file's folder, as a Save elsewhere in the window sends.
    fn nw_files_changed(&mut self) {
        let ctx = self.drv.ctx.clone();
        let dirs = vec![self.root.clone()];
        self.b
            .event(&ctx, BrowserEvent::FilesChanged { host: None, dirs });
        self.settle();
        self.drv.idle(&mut self.b, 2);
    }
}

/// A wide window: the status row's whole line.
fn wide() -> Fx {
    let mut fx = fixture();
    fx.drv.resize(1600.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.settle();
    fx
}

fn ctrl(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        },
    }
}

/// E47: the start opens the editor at once on an empty buffer of a new file's session, saying it
/// is new; Esc, nothing typed, ends xtools (`exit=editor`) with no file and no journal.
#[test]
fn the_start_opens_an_empty_editor_and_esc_leaves_nothing() {
    let mut fx = wide();
    fx.nw_start();
    assert_eq!(fx.nw().name, NEW, "{}", fx.b.status_line().text);
    assert_eq!(fx.nw_bytes(), b"");
    assert!(fx.nw_absent());
    let said = fx.nw_said();
    assert!(
        said.contains("new.txt is new — created at its first Save"),
        "{said}"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.drv.closed(), "exit=editor: xtools ends with the editor");
    assert!(!Path::new(&fx.nw_path()).exists());
    assert_eq!(fx.nw_journals(), Vec::<PathBuf>::new());
}

/// A hook's own `edit=` of a name that names nothing — no new file's mark — is the error it was:
/// no editor, the read's reason, nothing made.
#[test]
fn an_edit_start_without_the_mark_is_the_error_it_was() {
    let mut fx = wide();
    fx.b.scripted(&crate::gui::State::parse(&format!("edit={NEW};exit=editor")).unwrap());
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.drv
        .until(&mut fx.b, 20, |b| b.ed.reading.is_none() && b.ready());
    assert!(fx.b.editing.is_none());
    let said = fx.b.status_line().text;
    assert!(
        said.contains(NEW) && said.contains("No such file"),
        "{said}"
    );
    assert!(!fx.drv.closed() && !Path::new(&fx.nw_path()).exists());
}

/// E47: Ctrl/⌘+S on the untouched buffer, in the window (where it is Save at once, E31), creates
/// an empty file; the session is the file's, and Esc then ends xtools with no journal left.
#[test]
fn ctrl_s_on_the_untouched_buffer_creates_an_empty_file() {
    let mut fx = wide();
    fx.nw_start();
    fx.drv.frame(&mut fx.b, vec![ctrl(Key::S)], Modifiers::NONE);
    fx.nw_quiet();
    assert_eq!(
        std::fs::read(fx.nw_path()).unwrap(),
        b"",
        "{}",
        fx.nw_said()
    );
    assert!(!fx.nw_absent(), "the file's session now");
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.drv.closed());
    assert_eq!(fx.nw_journals(), Vec::<PathBuf>::new());
}

/// E47: typed, then Esc — the usual close prompt; its Save (three to the left of Cancel) creates
/// the file and xtools ends with it.
#[test]
fn typed_then_the_prompts_save_creates_it_and_ends() {
    let mut fx = wide();
    fx.nw_start();
    fx.typed("hi");
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.nw().view.asking(), "the close prompt");
    for _ in 0..3 {
        fx.key(Key::ArrowLeft);
    }
    fx.key(Key::Enter);
    fx.nw_quiet();
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.drv.closed(), "a Save that lands ends xtools");
    assert_eq!(std::fs::read_to_string(fx.nw_path()).unwrap(), "hi");
    assert_eq!(fx.nw_journals(), Vec::<PathBuf>::new());
}

/// §9.4 on a new file: nothing there is as it was — no `deleted` line; a file that appears under
/// unsaved edits is said (`appeared on disk — Save will ask`), and Save is E22's conflict with
/// Overwrite, nothing written over it.
#[test]
fn the_look_says_nothing_while_nothing_is_there_and_an_appeared_file_is_said() {
    let mut fx = wide();
    fx.nw_start();
    fx.typed("mine");
    fx.nw_files_changed();
    let said = fx.nw_said();
    assert!(
        !said.contains("deleted") && !said.contains("on disk"),
        "{said}"
    );
    std::fs::write(fx.nw_path(), "theirs\n").unwrap();
    fx.nw_files_changed();
    let said = fx.nw_said();
    assert!(
        said.contains("new.txt appeared on disk — Save will ask"),
        "{said}"
    );
    fx.key(Key::F2);
    fx.nw_quiet();
    assert!(fx.nw().view.asking(), "the conflict dialog");
    let screen = fx.nw_screen();
    assert!(
        screen.contains("appeared on disk since the editor opened") && screen.contains("Overwrite"),
        "{screen}"
    );
    assert_eq!(std::fs::read_to_string(fx.nw_path()).unwrap(), "theirs\n");
}

/// §9.4 on a new file with nothing typed: a file that appears is read, as a clean editor's file
/// that changed is, and the session is that file's from then on.
#[test]
fn a_file_that_appears_under_a_clean_buffer_is_read() {
    let mut fx = wide();
    fx.nw_start();
    std::fs::write(fx.nw_path(), "theirs\n").unwrap();
    fx.nw_files_changed();
    fx.nw_quiet();
    assert_eq!(fx.nw_bytes(), b"theirs\n", "{}", fx.nw_said());
    assert!(!fx.nw_absent(), "that file's session");
}

/// §9.4 on a new file: what is there decides, never its stat — an empty file dated the Unix epoch,
/// as `Baseline::absent` is, is a file that appeared all the same: read into a clean editor (the
/// session that file's), and said over typed text.
#[test]
fn an_empty_file_dated_the_epoch_that_appears_is_a_file() {
    let epoch_file = |path: &str| {
        let f = std::fs::File::create(path).unwrap();
        f.set_modified(std::time::UNIX_EPOCH).unwrap();
    };
    let mut fx = wide();
    fx.nw_start();
    epoch_file(&fx.nw_path());
    fx.nw_files_changed();
    fx.nw_quiet();
    assert!(!fx.nw_absent(), "read: that file's session");
    let said = fx.nw_said();
    assert!(said.contains("the file was read again"), "{said}");
    let mut fx = wide();
    fx.nw_start();
    fx.typed("mine");
    epoch_file(&fx.nw_path());
    fx.nw_files_changed();
    let said = fx.nw_said();
    assert!(
        said.contains("new.txt appeared on disk — Save will ask"),
        "{said}"
    );
    assert_eq!(fx.nw_bytes(), b"mine");
}

/// The switch to another machine (10 §7.4) carries the editor's path, read there: refused while
/// the file is not made, one line, nothing held for later; once F2 has made it, it goes.
#[test]
fn the_switch_to_another_machine_waits_for_the_first_save() {
    let mut fx = wide();
    fx.nw_start();
    fx.typed("hi");
    assert_eq!(fx.b.before_switch("box"), Before::Held);
    assert!(!fx.b.switch_due(), "refused: nothing asks for it again");
    fx.drv.idle(&mut fx.b, 2);
    assert!(!fx.b.switch_asking(), "no question");
    let line =
        "not switched to box: new.txt is not created yet — Save it first; the switch carries saved files";
    assert!(fx.nw_said().contains(line), "{}", fx.nw_said());
    assert!(fx.b.status.text.contains(line), "{}", fx.b.status.text);
    fx.key(Key::F2);
    fx.nw_quiet();
    assert_eq!(std::fs::read_to_string(fx.nw_path()).unwrap(), "hi");
    assert_eq!(fx.b.before_switch("box"), Before::Go);
}

/// §9.5: a new file's session keeps a journal once typed in; killed, the next start of the same
/// new file offers its recovery row over the empty buffer; Restore brings the text back, and F2
/// creates the file holding it.
#[test]
fn a_killed_new_file_comes_back_at_the_next_start() {
    let mut fx = wide();
    fx.nw_start();
    fx.typed("kept text");
    let t0 = Instant::now();
    loop {
        let e = fx.b.editing.as_mut().expect("the editor is open");
        let session = e.session.as_mut().expect("a new file's session");
        match session.keep(e.view.editor()) {
            crate::journal::Keep::Kept => break,
            crate::journal::Keep::Keeping if t0.elapsed() < Duration::from_secs(30) => {
                std::thread::sleep(Duration::from_millis(2))
            }
            other => panic!("{other:?}"),
        }
    }
    // The kill: the session goes without closing, its journal stays.
    let ctx = fx.drv.ctx.clone();
    drop(fx.b.editing.as_mut().and_then(|e| e.session.take()));
    fx.b.close_editor(&ctx, Leaving::Switch);
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(fx.nw_journals().len(), 1, "the kill left its journal");
    assert!(!Path::new(&fx.nw_path()).exists());
    fx.nw_start();
    let screen = fx.nw_screen();
    assert!(screen.contains("[ Restore ]"), "{screen}");
    assert_eq!(fx.nw_bytes(), b"", "behind the row: the empty new file");
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.nw_quiet();
    assert_eq!(fx.nw_bytes(), b"kept text");
    assert!(fx.nw_absent(), "still a new file's session");
    fx.key(Key::F2);
    fx.nw_quiet();
    assert_eq!(
        std::fs::read_to_string(fx.nw_path()).unwrap(),
        "kept text",
        "{}",
        fx.nw_said()
    );
}

/// The switch within one process (10 §7.2, EW-1's way): the browser moves to the other backend
/// with the new file's editor as it is — its unsaved text and its new file's session — and a Save
/// there creates the file.
#[test]
fn the_switch_in_one_process_carries_the_new_file() {
    let mut fx = wide();
    crate::gui::mark_terminal(&fx.drv.ctx);
    fx.nw_start();
    fx.typed("hi");
    // The window: the same browser on another context.
    let mut window = Driver::new(1000.0, 700.0);
    window.idle(&mut fx.b, 3);
    assert_eq!(fx.nw().backend, crate::edit::arm::Backend::Window);
    assert_eq!(fx.nw_bytes(), b"hi");
    assert!(fx.nw_absent(), "the new file's session came with it");
    window.frame(&mut fx.b, vec![ctrl(Key::S)], command(false));
    window.until(&mut fx.b, 20, |b| b.ready());
    window.idle(&mut fx.b, 2);
    assert_eq!(std::fs::read_to_string(fx.nw_path()).unwrap(), "hi");
}

/// Ctrl/⌘+R and F4 (to the viewer) on a new file not there yet: Ctrl+R over typed text asks
/// first, as over any unsaved edits; over nothing typed it reads, fails and says so, the editor
/// and its new file's session staying. F4 with nothing typed leaves the editor for the viewer,
/// which finds nothing and says so; nothing is made either way.
#[test]
fn ctrl_r_and_f4_on_a_file_not_there_yet() {
    let mut fx = wide();
    fx.nw_start();
    fx.typed("hi");
    fx.drv.key(&mut fx.b, Key::R, command(false));
    fx.drv.idle(&mut fx.b, 2);
    assert!(
        fx.nw().view.asking(),
        "the close prompt, over unsaved edits"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(fx.nw_bytes(), b"hi");
    let mut fx = wide();
    fx.nw_start();
    fx.drv.key(&mut fx.b, Key::R, command(false));
    fx.nw_quiet();
    let said = fx.nw_said();
    assert!(said.contains("No such file"), "{said}");
    assert!(fx.nw_absent(), "the editor and its new file's session stay");
    fx.key(Key::F4);
    fx.settle();
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_none() && !fx.drv.closed());
    let said = fx.b.status_line().text;
    assert!(said.contains("No such file"), "{said}");
    assert!(!Path::new(&fx.nw_path()).exists());
    assert_eq!(fx.nw_journals(), Vec::<PathBuf>::new());
}

/// §9.5 on a new file, by the window's own passes (no direct `keep`): typed text is told to the
/// journal within its 250 ms, and the row says `unsaved — kept`; the window then goes (the
/// browser dropped, its session closed with the edits unsaved), and a start again on the same
/// path offers the row, whose Restore gives the typed text back.
#[test]
fn text_the_passes_kept_comes_back_after_the_window_went() {
    let mut fx = wide();
    fx.nw_start();
    fx.typed("kept by the passes");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !fx.nw_said().contains("unsaved — kept") {
        assert!(Instant::now() < deadline, "never kept: {}", fx.nw_said());
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fx.nw_journals().len(), 1, "its journal");
    // The window goes: a browser of its own on the same folder and cache, as the next run's.
    let fresh = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: fx.root.clone(),
        cache: fx.cache.clone(),
        state_dir: fx._tmp.path().join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: None,
    });
    drop(std::mem::replace(&mut fx.b, fresh));
    assert_eq!(fx.nw_journals().len(), 1, "the unsaved edits stay kept");
    assert!(!Path::new(&fx.nw_path()).exists());
    fx.drv = Driver::new(1600.0, 640.0);
    fx.settle();
    fx.nw_start();
    let screen = fx.nw_screen();
    assert!(screen.contains("[ Restore ]"), "{screen}");
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.nw_quiet();
    assert_eq!(fx.nw_bytes(), b"kept by the passes");
    assert!(fx.nw_absent(), "a new file's session again");
}
