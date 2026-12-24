//! X5's ED-layout (`.prd/12-editor.md` §14): F4 edits in place — the column and the editor laid as
//! rule 1a says (EL-1, EL-2, EL-3, EL-6), the keys bound (EK-2 to EK-5), a Save and the views
//! after it (ES-1's view half), sopen's own changes (ES-4) and the switch (EW-1, EW-2), through
//! the browser's own window with real egui events. Each test is named by its §14 id.

use super::*;
use crate::edit::arm::Backend;
use crate::gui::cells;
use crate::gui::edit::Exit as Leaving;
use crate::gui::testkit::command;
use editing::Focus;
use std::time::Duration;

/// Passes past the 150 ms commit.
const REST: usize = 12;

/// 80×25 and 160×40 cells (12 §4's two sizes).
const SMALL: (f32, f32) = (640.0, 400.0);
const LARGE: (f32, f32) = (1280.0, 640.0);

impl Fx {
    /// The bar rests on `name`: its preview is on screen.
    fn ed_bar_on(&mut self, name: &str) {
        self.select(name);
        self.drv.idle(&mut self.b, REST);
        self.settle();
        self.drv.idle(&mut self.b, 2);
    }

    /// Passes until `done` (at most 20 s), then two more.
    fn ed_wait(&mut self, done: impl FnMut(&Browser) -> bool) {
        self.drv.until(&mut self.b, 20, done);
        self.drv.idle(&mut self.b, 2);
    }

    /// F4 on `name`, and the editor open and drawn.
    fn ed_open(&mut self, name: &str) {
        self.ed_bar_on(name);
        self.key(Key::F4);
        self.ed_wait(|b| b.editing.is_some() && b.ready());
        assert!(self.b.editing.is_some(), "{name}: {}", self.b.status.text);
    }

    fn ed(&self) -> &editing::Editing {
        self.b.editing.as_ref().expect("the editor is open")
    }

    /// The document's bytes.
    fn ed_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.ed().view.editor().buffer().write_to(&mut out).unwrap();
        out
    }

    /// The screen as the terminal lays it, `cols` × `rows`, a string per row.
    fn ed_rows(&self, cols: u16, rows: u16) -> Vec<String> {
        let layers = cells::layers(&self.drv.ctx);
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, cols, rows);
        (0..rows)
            .map(|y| cells::row_text(&screen.buf, y).0)
            .collect()
    }

    /// One pass with `events`.
    fn ed_pass(&mut self, events: Vec<Event>) {
        self.drv.frame(&mut self.b, events, Modifiers::NONE);
    }

    fn ed_said(&self) -> String {
        let layers = cells::layers(&self.drv.ctx);
        let grid = Grid::over(self.drv.ctx.content_rect());
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, grid.cols, grid.rows);
        cells::row_text(&screen.buf, grid.rows - 2).0
    }

    /// The editor closed for good, its edits dropped (a test's reset between inputs).
    fn ed_drop(&mut self) {
        let ctx = self.drv.ctx.clone();
        if let Some(session) = self.b.editing.as_mut().and_then(|e| e.session.take()) {
            session.discard();
        }
        self.b.close_editor(&ctx, Leaving::Switch);
        self.drv.idle(&mut self.b, 2);
    }
}

fn fixture_at((w, h): (f32, f32)) -> Fx {
    let mut fx = fixture();
    fx.drv.resize(w, h);
    fx.drv.idle(&mut fx.b, 2);
    fx.settle();
    fx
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

fn mtime(path: &str) -> std::time::SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

/// The backups a Save made, under the cache.
fn backups(fx: &Fx) -> usize {
    let dir = fx.cache.join(".backup");
    walk(&dir)
}

fn walk(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| match e.file_type().is_ok_and(|t| t.is_dir()) {
                true => walk(&e.path()),
                false => 1,
            })
            .sum()
    })
}

// ---------------------------------------------------------------------------------------------
// The layout.

/// EL-1 (12 §4, §6.1): 80×25 and 160×40, preview mode, the bar on a text file, F4 → the column
/// of 24 / 40 cells with `[Dir]─Git─` in its top border, the edit window beside it with `[■]`,
/// the name and `[↕]`, 49 / 113 text columns, the title row's menus and views, the editor's
/// F-key row; Esc → the screen as before F4.
#[test]
fn el1_f4_lays_the_column_and_the_editor() {
    for ((w, h), column, text) in [(SMALL, 24usize, 49usize), (LARGE, 40, 113)] {
        let (cols, rows) = ((w / 8.0) as u16, (h / 16.0) as u16);
        let mut fx = fixture_at((w, h));
        fx.ed_bar_on("main.rs");
        let before = fx.ed_rows(cols, rows);
        assert!(before[1].contains("main.rs"), "the preview: {before:#?}");
        fx.key(Key::F4);
        fx.ed_wait(|b| b.editing.is_some() && b.ready());
        let after = fx.ed_rows(cols, rows);
        let cells: Vec<Vec<char>> = after.iter().map(|r| r.chars().collect()).collect();
        let size = format!("{cols}x{rows}");
        assert!(
            after[0].starts_with(" xtools  File  Edit  Search  Block  Git"),
            "{size}: {}",
            after[0]
        );
        assert!(after[0].contains("1 Text·2 Hex·3 Raw"), "{}", after[0]);
        assert!(after[1].starts_with("┌[Dir]─Git─"), "{size}: {}", after[1]);
        assert_eq!(cells[1][column - 1], '┐', "{size}: the column's edge");
        assert_eq!(cells[1][column], '╔', "{size}: the editor's corner");
        assert_eq!(cells[1][usize::from(cols) - 1], '╗');
        assert!(
            after[1].contains("[■]")
                && after[1].contains("main.rs")
                && after[1].contains("1═[↕]═╗")
        );
        // The gutter (five cells), then the text: `text` columns to the scroll bar.
        let first: String = cells[2][column + 6..].iter().collect();
        assert!(first.starts_with("// a comment"), "{size}: {}", after[2]);
        assert_eq!(usize::from(cols) - 1 - (column + 6), text, "{size}");
        assert!(
            after[usize::from(rows) - 3].starts_with("└")
                && after[usize::from(rows) - 3].contains("╚══ 1:1 ═")
        );
        assert!(
            after[usize::from(rows) - 2].starts_with(" Insert Indent │ Rust │ UTF-8 │ LF"),
            "{}",
            after[usize::from(rows) - 2]
        );
        assert!(
            after[usize::from(rows) - 1].starts_with("1Help"),
            "{}",
            after[usize::from(rows) - 1]
        );
        for label in [
            "2Save", "3Exit", "4View", "5Save", "6Panel", "7SaveAs", "9View", "10Menu",
        ] {
            assert!(after[usize::from(rows) - 1].contains(label), "{label}");
        }
        fx.key(Key::Escape);
        fx.drv.idle(&mut fx.b, REST);
        fx.settle();
        fx.drv.idle(&mut fx.b, 2);
        assert!(fx.b.editing.is_none());
        assert_eq!(
            fx.ed_rows(cols, rows),
            before,
            "{size}: Esc → the screen before F4"
        );
    }
}

/// EL-2 (12 §6.2): F4 with the right list active puts that list in the column at the left, and
/// Esc gives both sides back as they were; dual mode; a folder → VS Code / Zed; a binary and a
/// text over 256 MiB → their lines, nothing read; Shift+F4 → VS Code / Zed with the file; F4 in
/// the Enter viewer → the editor at its place, Esc → the viewer.
#[test]
fn el2_each_way_into_the_editor() {
    let mut fx = fixture();
    // The right list active: its folder in the column, the left panel's kept.
    let alpha = format!("{}/alpha", fx.root);
    fx.b.list(Some(1), alpha.clone(), None, None);
    fx.settle();
    fx.key(Key::Tab);
    assert_eq!(fx.b.active, 1);
    fx.ed_open("inner.txt");
    assert_eq!(
        fx.b.panels[fx.b.active].dir, alpha,
        "the active list in the column"
    );
    assert_eq!(
        fx.b.shown.as_ref().map(|s| s[0].clone()),
        Some(view::Content::List)
    );
    fx.key(Key::Escape);
    fx.settle();
    assert_eq!(
        (fx.b.active, fx.b.panels[1].dir.clone()),
        (1, alpha.clone())
    );
    assert_eq!(fx.b.panels[0].dir, fx.root, "the left panel as it was");
    // The left list active (the panels swap under the editor and swap back).
    fx.key(Key::Tab);
    assert_eq!(fx.b.active, 0);
    fx.ed_open("notes.txt");
    assert_eq!(fx.b.panels[fx.b.active].dir, fx.root);
    fx.key(Key::Escape);
    fx.settle();
    assert_eq!(
        (fx.b.active, fx.b.panels[0].dir.clone()),
        (0, fx.root.clone())
    );
    assert_eq!(fx.b.panels[1].dir, alpha);
    // Dual mode.
    fx.key(Key::F9);
    fx.ed_open("zeta.md");
    assert_eq!(fx.b.mode, view::Mode::Dual, "the mode is kept underneath");
    fx.key(Key::Escape);
    fx.settle();
    assert_eq!(fx.b.shown, Some([view::Content::List, view::Content::List]));
    fx.key(Key::F9);
    // A folder: VS Code / Zed.
    fx.ed_bar_on("beta");
    fx.key(Key::F4);
    fx.ed_wait(|b| b.launches.is_empty());
    assert_eq!(
        fx.launched.lock().unwrap().last(),
        Some(&(format!("{}/beta", fx.root), true))
    );
    assert!(fx.b.editing.is_none());
    // A binary by its name: its line, nothing read.
    fx.ed_bar_on("photo.png");
    fx.key(Key::F4);
    assert!(fx.b.ed.reading.is_none() && fx.b.editing.is_none());
    assert!(
        fx.b.status.text.starts_with("photo.png is not text"),
        "{}",
        fx.b.status.text
    );
    // One by its bytes (no extension that tells): refused after the sniff.
    std::fs::write(format!("{}/blob", fx.root), [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
    // A text over 256 MiB: the size and the limit said, nothing read (a sparse file).
    let big = std::fs::File::create(format!("{}/huge.log", fx.root)).unwrap();
    big.set_len(300 << 20).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.ed_bar_on("huge.log");
    fx.key(Key::F4);
    assert!(fx.b.ed.reading.is_none() && fx.b.editing.is_none());
    assert!(
        fx.b.status.text.contains("at most 256 MiB"),
        "{}",
        fx.b.status.text
    );
    fx.ed_bar_on("blob");
    fx.key(Key::F4);
    fx.ed_wait(|b| b.ed.reading.is_none());
    assert!(fx.b.editing.is_none());
    assert!(
        fx.b.status.text.starts_with("blob is not text"),
        "{}",
        fx.b.status.text
    );
    // Shift+F4: the file in VS Code / Zed.
    fx.ed_bar_on("notes.txt");
    fx.drv.key(&mut fx.b, Key::F4, Modifiers::SHIFT);
    fx.ed_wait(|b| b.launches.is_empty());
    assert_eq!(
        fx.launched.lock().unwrap().last(),
        Some(&(format!("{}/notes.txt", fx.root), false))
    );
    assert!(fx.b.editing.is_none());
    // The Enter viewer: F4 → the editor, Esc → the viewer again.
    fx.open("main.rs");
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(fx.b.viewer.is_none() && fx.b.editing.is_some());
    fx.key(Key::Escape);
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    assert!(
        fx.b.viewer.is_some() && fx.b.editing.is_none(),
        "back in the viewer"
    );
}

/// EL-3 (12 §6.3): the column's keys — F6 to it and back, Tab to the Git tab (outside a work
/// tree it says so) and back, F2 on the edited file refused, F9, F10 and Ctrl/⌘+U nothing,
/// Ctrl/⌘+G refused with its line, Esc to the editor; F3 on another text file with unsaved
/// edits → the close prompt on Cancel, Enter → still the first file.
#[test]
fn el3_the_columns_keys() {
    let mut fx = fixture_at(SMALL);
    fx.ed_open("main.rs");
    assert_eq!(fx.ed().focus, Focus::Text);
    fx.key(Key::F6);
    assert_eq!(fx.ed().focus, Focus::Column);
    let rows = fx.ed_rows(80, 25);
    assert!(
        rows[24].contains("6Edit") && !rows[24].contains("5Copy"),
        "{}",
        rows[24]
    );
    // Tab: the Git tab, outside a work tree; Tab back.
    fx.key(Key::Tab);
    assert_eq!(fx.ed().layout.tab, view::Tab::Git);
    let rows = fx.ed_rows(80, 25);
    assert!(rows[1].starts_with("╔═Dir═[Git]"), "{}", rows[1]);
    assert!(rows[2].contains("not in a git work tree"), "{}", rows[2]);
    fx.key(Key::Tab);
    assert_eq!(fx.ed().layout.tab, view::Tab::Dir);
    // F2 on the edited file: refused.
    let main = fx.b.panels[fx.b.active]
        .entries
        .iter()
        .position(|e| e.name == "main.rs")
        .unwrap();
    fx.b.panels[fx.b.active].highlight = main;
    fx.key(Key::F2);
    assert!(fx.b.ops.renaming().is_none());
    assert!(fx
        .b
        .status
        .text
        .contains("is open in the editor — leave it to rename it"));
    // F9, F10, Ctrl/⌘+U: nothing; Ctrl/⌘+G: its line.
    let (mode, dir0, dir1) = (
        fx.b.mode,
        fx.b.panels[0].dir.clone(),
        fx.b.panels[1].dir.clone(),
    );
    fx.key(Key::F9);
    fx.key(Key::F10);
    fx.with_cmd(Key::U);
    assert_eq!((fx.b.mode, fx.b.tree.is_none()), (mode, true));
    assert_eq!(
        (fx.b.panels[0].dir.clone(), fx.b.panels[1].dir.clone()),
        (dir0, dir1)
    );
    fx.with_cmd(Key::G);
    assert!(
        fx.b.status.text.contains("the Git tab is here"),
        "{}",
        fx.b.status.text
    );
    // Esc: the keyboard to the editor.
    fx.key(Key::Escape);
    assert_eq!(fx.ed().focus, Focus::Text);
    // An edit, then F3 on another text file in the column: the prompt on Cancel; Enter stays.
    fx.typed("x");
    assert!(!fx.ed().view.editor().buffer().is_saved());
    fx.key(Key::F6);
    let notes = fx.b.panels[fx.b.active]
        .entries
        .iter()
        .position(|e| e.name == "notes.txt")
        .unwrap();
    fx.b.panels[fx.b.active].highlight = notes;
    fx.key(Key::F3);
    assert!(fx.ed().view.asking(), "the close prompt");
    fx.key(Key::Enter);
    assert!(!fx.ed().view.asking());
    assert_eq!(fx.ed().name, "main.rs", "still the first file");
    assert!(fx.ed_bytes().starts_with(b"x// a comment"));
}

impl Fx {
    fn with_cmd(&mut self, key: Key) {
        self.drv.key(&mut self.b, key, Modifiers::COMMAND);
    }
}

/// EL-6 (E40): `git_wide` is saved and cleared at F4 and back as it was at Esc; the column's
/// `[↕]` (Options → Column) hides and shows it, F6 shows it again.
#[test]
fn el6_git_wide_comes_back_and_the_column_hides() {
    let mut fx = fixture();
    fx.b.git.wide = true;
    fx.ed_open("notes.txt");
    assert!(!fx.b.git.wide, "cleared under the editor");
    fx.b.editing.as_mut().unwrap().layout.column = false;
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(
        fx.b.shown,
        Some([view::Content::Editor, view::Content::Editor])
    );
    fx.key(Key::F6);
    assert!(fx.ed().layout.column, "F6 shows it again");
    assert_eq!(fx.ed().focus, Focus::Column);
    fx.key(Key::F6);
    fx.key(Key::Escape);
    fx.settle();
    assert!(fx.b.git.wide, "back as before F4");
}

// ---------------------------------------------------------------------------------------------
// The keys.

/// A window that says the editor has the keyboard (12 E5) and keeps every key event of its pass.
struct EditorKeys {
    on: bool,
    seen: Vec<Event>,
}

impl crate::gui::Window for EditorKeys {
    fn ui(&mut self, ui: &mut egui::Ui) {
        crate::gui::set_editor_keys(ui.ctx(), self.on);
        let keys = ui.input(|i| {
            (i.events.iter())
                .filter(|e| matches!(e, Event::Key { pressed: true, .. } | Event::Text(_)))
                .cloned()
                .collect::<Vec<_>>()
        });
        self.seen.extend(keys);
        chrome::key_panel_cells(ui, "ek2-keys", crate::gui::edit::KEYS);
    }

    fn ready(&self) -> bool {
        true
    }
}

fn pressed(seen: &[Event], key: Key) -> usize {
    (seen.iter())
        .filter(|e| matches!(e, Event::Key { key: k, pressed: true, .. } if *k == key))
        .count()
}

/// EK-2 (E5): with the editor holding the keyboard the shell's hook makes no F2 or F5 of a
/// digit — Cmd/Ctrl+5 stays the digit with its modifiers, its repeats too; one held as F5 from
/// before has its repeats dropped; a real F5 and Cmd/Ctrl+5 in one pass are one F5 and one 5; a
/// click on slot 5 is F5; Cmd/Ctrl+4, +6, +7 are F4, F6, F7 as ever; in the list Cmd/Ctrl+5 is F5.
#[test]
fn ek2_the_hook_makes_no_f2_or_f5_from_a_digit() {
    let cmd = command(false);
    let digit = |key: Key, pressed: bool, repeat: bool| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat,
        modifiers: cmd,
    };
    let mut drv = Driver::new(640.0, 400.0);
    let mut win = EditorKeys {
        on: true,
        seen: Vec::new(),
    };
    drv.idle(&mut win, 2);
    for key in [Key::Num5, Key::Num2] {
        win.seen.clear();
        drv.frame(&mut win, vec![digit(key, true, false)], cmd);
        drv.frame(&mut win, vec![digit(key, true, true)], cmd);
        drv.frame(&mut win, vec![digit(key, false, false)], cmd);
        assert_eq!(
            (pressed(&win.seen, Key::F5), pressed(&win.seen, Key::F2)),
            (0, 0),
            "{key:?}"
        );
        assert_eq!(
            pressed(&win.seen, key),
            2,
            "{key:?}: the digit, its repeat too"
        );
        assert!(
            win.seen.iter().all(|e| !matches!(e, Event::Text(_))),
            "no text"
        );
    }
    // A real F5 and Cmd/Ctrl+5 in one pass: one F5, one 5.
    win.seen.clear();
    drv.frame(
        &mut win,
        vec![
            press(Key::F5, Modifiers::NONE),
            digit(Key::Num5, true, false),
        ],
        cmd,
    );
    drv.frame(&mut win, vec![digit(Key::Num5, false, false)], cmd);
    assert_eq!(
        (pressed(&win.seen, Key::F5), pressed(&win.seen, Key::Num5)),
        (1, 1)
    );
    // Cmd/Ctrl+4, +6, +7: F4, F6, F7 as ever.
    win.seen.clear();
    for key in [Key::Num4, Key::Num6, Key::Num7] {
        drv.frame(&mut win, vec![digit(key, true, false)], cmd);
        drv.frame(&mut win, vec![digit(key, false, false)], cmd);
    }
    for f in [Key::F4, Key::F6, Key::F7] {
        assert_eq!(pressed(&win.seen, f), 1, "{f:?}");
    }
    // A click on slot 5's label: F5, and only F5.
    win.seen.clear();
    let grid = Grid::over(drv.ctx.content_rect());
    let (_, label) = chrome::key_cells(grid.cols, 5);
    let at = grid
        .rect(cells::Cells::new(label.x + 1, grid.rows - 1, 1, 1))
        .center();
    drv.click(&mut win, at);
    drv.idle(&mut win, 2);
    assert_eq!(
        (pressed(&win.seen, Key::F5), pressed(&win.seen, Key::F2)),
        (1, 0),
        "slot 5 clicked"
    );
    // Held as F5 in the list, then the editor takes the keyboard: its repeats are dropped.
    win.on = false;
    win.seen.clear();
    drv.idle(&mut win, 1);
    drv.frame(&mut win, vec![digit(Key::Num5, true, false)], cmd);
    assert_eq!(
        pressed(&win.seen, Key::F5),
        1,
        "in the list Cmd/Ctrl+5 is F5"
    );
    win.on = true;
    drv.idle(&mut win, 1);
    win.seen.clear();
    drv.frame(&mut win, vec![digit(Key::Num5, true, true)], cmd);
    drv.frame(&mut win, vec![digit(Key::Num5, true, true)], cmd);
    assert_eq!(
        pressed(&win.seen, Key::F5) + pressed(&win.seen, Key::Num5),
        0,
        "repeats dropped"
    );
    drv.frame(&mut win, vec![digit(Key::Num5, false, false)], cmd);
    assert!(!drv.ctx.input(|i| i.key_down(Key::F5)), "F5 let go");
    // Through the browser's editor: Cmd/Ctrl+5 saves nothing and says so.
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("x");
    let before = std::fs::read(format!("{}/notes.txt", fx.root)).unwrap();
    fx.drv.key(&mut fx.b, Key::Num5, cmd);
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(
        std::fs::read(format!("{}/notes.txt", fx.root)).unwrap(),
        before
    );
    assert!(
        fx.ed_said().contains("this key arrived as Ctrl+5"),
        "{}",
        fx.ed_said()
    );
}

/// EK-3 (E5, E31, E34; its local part, in the window driver and as a terminal by the context's
/// mark): from a fresh editor holding an edit, no input outside §5.3's list writes the file — every
/// Ctrl/⌘ and Alt letter and digit, every F-key but F2 and F5, and after Ctrl+K, Ctrl+S (a
/// terminal's `^S`) and Esc every printable letter, Enter and Esc — the file's bytes and mtime
/// unchanged and no backup made; the positive controls save once each: F2, F5, Ctrl+S then F2,
/// Ctrl+K s, Ctrl+K F5; `^S` then C a copy beside it.
#[test]
fn ek3_no_save_from_a_key_not_meant_as_save() {
    let mut fx = fixture();
    crate::gui::mark_terminal(&fx.drv.ctx);
    let path = format!("{}/notes.txt", fx.root);
    let (bytes, time) = (std::fs::read(&path).unwrap(), mtime(&path));
    let ctrl = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };
    let letters = || (b'A'..=b'Z').map(|c| Key::from_name(&(c as char).to_string()).unwrap());
    let digits = || (0..10).map(|d| Key::from_name(&d.to_string()).unwrap());
    let mut inputs: Vec<Vec<Event>> = Vec::new();
    for k in letters().chain(digits()) {
        // Ctrl+Q and +W are the shell's close (E8): their own test (EK-4).
        if !matches!(k, Key::Q | Key::W) {
            inputs.push(vec![press(k, ctrl)]);
        }
        inputs.push(vec![press(k, Modifiers::ALT)]);
    }
    for f in [
        Key::F1,
        Key::F3,
        Key::F4,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
    ] {
        inputs.push(vec![press(f, Modifiers::NONE)]);
    }
    for first in [
        press(Key::K, ctrl),
        press(Key::S, ctrl),
        press(Key::Escape, Modifiers::NONE),
    ] {
        for k in letters().filter(|k| !matches!(k, Key::S | Key::C)) {
            inputs.push(vec![
                first.clone(),
                press(k, Modifiers::NONE),
                Event::Text(k.name().to_lowercase()),
            ]);
        }
        inputs.push(vec![first.clone(), press(Key::Enter, Modifiers::NONE)]);
        inputs.push(vec![first.clone(), press(Key::Escape, Modifiers::NONE)]);
    }
    // `^S` then S, Space, F5, a second Ctrl+S: cancelled, untyped.
    for then in [
        press(Key::S, Modifiers::NONE),
        press(Key::Space, Modifiers::NONE),
        press(Key::F5, Modifiers::NONE),
        press(Key::S, ctrl),
    ] {
        inputs.push(vec![press(Key::S, ctrl), then]);
    }
    fx.ed_open("notes.txt");
    fx.ed_drop();
    for input in &inputs {
        fx.key(Key::F4);
        fx.ed_wait(|b| b.editing.is_some() && b.ready());
        fx.typed("x");
        for e in input {
            fx.ed_pass(vec![e.clone()]);
        }
        fx.drv.idle(&mut fx.b, 2);
        // A Save a key started would run on the editor's worker: waited for, so no write
        // passes unseen.
        fx.drv.until(&mut fx.b, 20, |b| {
            b.editing.as_ref().is_none_or(|e| e.quiet())
        });
        let label = format!("{input:?}");
        // F1's help (Ctrl+1, Alt+1) has the keys until Esc.
        if crate::gui::help::is_open(&fx.drv.ctx) {
            fx.key(Key::Escape);
        }
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{label}");
        assert_eq!(mtime(&path), time, "{label}");
        assert_eq!(backups(&fx), 0, "{label}");
        // An exit it asked for is a prompt, answered Cancel by the reset.
        if fx.b.editing.is_none() {
            fx.settle();
            fx.ed_bar_on("notes.txt");
            continue;
        }
        fx.ed_drop();
        fx.ed_bar_on("notes.txt");
    }
    // The positive controls: each saves once.
    let controls: Vec<Vec<Event>> = vec![
        vec![press(Key::F5, Modifiers::NONE)],
        vec![press(Key::F2, Modifiers::NONE)],
        vec![press(Key::S, ctrl), press(Key::F2, Modifiers::NONE)],
        vec![
            press(Key::K, ctrl),
            press(Key::S, Modifiers::NONE),
            Event::Text("s".into()),
        ],
        vec![press(Key::K, ctrl), press(Key::F5, Modifiers::NONE)],
    ];
    for (n, input) in controls.iter().enumerate() {
        fx.key(Key::F4);
        fx.ed_wait(|b| b.editing.is_some() && b.ready());
        fx.typed("y");
        for e in input {
            fx.ed_pass(vec![e.clone()]);
        }
        fx.ed_quiet();
        let now = std::fs::read(&path).unwrap();
        assert_eq!(now.len(), bytes.len() + n + 1, "{input:?} saved");
        assert!(fx.ed().view.editor().buffer().is_saved(), "{input:?}");
        fx.key(Key::Escape);
        fx.settle();
        fx.ed_bar_on("notes.txt");
    }
    // `^S` then C: a copy beside it, the file unchanged.
    let saved = std::fs::read(&path).unwrap();
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    fx.typed("z");
    fx.ed_pass(vec![press(Key::S, ctrl)]);
    fx.ed_pass(vec![
        press(Key::C, Modifiers::NONE),
        Event::Text("c".into()),
    ]);
    fx.ed_quiet();
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    let copy = std::fs::read(format!("{}/notes.edited.txt", fx.root)).expect("the copy");
    assert!(copy.starts_with(b"z"));
}

/// EK-4 (E7, E8): in a terminal Ctrl+Z after a typed word undoes it with the hint once, and
/// F10 E R brings it back; Ctrl/⌘+Q with unsaved edits → the close prompt on Cancel, Enter →
/// still editing, the edit there; with a clean editor → the window closes.
#[test]
fn ek4_undo_redo_and_close() {
    let mut fx = fixture();
    fx.drv.as_shell();
    crate::gui::mark_terminal(&fx.drv.ctx);
    fx.ed_open("notes.txt");
    fx.typed("word");
    fx.drv.key(&mut fx.b, Key::Z, command(false));
    assert_eq!(fx.ed_bytes(), b"plain notes\n");
    assert!(fx.ed_said().contains("Redo: F10 E R"), "{}", fx.ed_said());
    for (k, t) in [(Key::F10, None), (Key::E, Some("e")), (Key::R, Some("r"))] {
        let mut events = vec![press(k, Modifiers::NONE)];
        events.extend(t.map(|t| Event::Text(t.into())));
        fx.ed_pass(events);
        fx.drv.idle(&mut fx.b, 1);
    }
    assert_eq!(fx.ed_bytes(), b"wordplain notes\n", "F10 E R redoes it");
    // ⌘Q / Ctrl+Q with unsaved edits: the prompt on Cancel; Enter keeps editing.
    fx.drv.key(&mut fx.b, Key::Q, command(false));
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.ed().view.asking(), "the close prompt");
    assert!(!fx.drv.window_closed);
    fx.key(Key::Enter);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_some() && !fx.drv.window_closed);
    assert_eq!(fx.ed_bytes(), b"wordplain notes\n");
    // Clean: the close goes through.
    fx.key(Key::F2);
    fx.ed_quiet();
    fx.drv.key(&mut fx.b, Key::Q, command(false));
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.drv.window_closed, "a clean editor lets the window close");
}

/// EK-5 (E9): in a terminal Ctrl+V (a key, no `Paste`: the translator's) and Shift+Ins change
/// nothing and name the terminal's paste; a bracketed paste of `a` CR LF `b` (the translator's
/// LF) into a CRLF file writes `61 0D 0A 62`, into an LF file `61 0A 62`, one undo step each.
#[test]
fn ek5_the_terminals_paste() {
    let mut fx = fixture();
    crate::gui::mark_terminal(&fx.drv.ctx);
    std::fs::write(format!("{}/crlf.txt", fx.root), b"one\r\ntwo\r\n").unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    for (name, want) in [
        ("crlf.txt", &b"a\r\nbone\r\ntwo\r\n"[..]),
        ("notes.txt", &b"a\nbplain notes\n"[..]),
    ] {
        fx.ed_open(name);
        let before = fx.ed_bytes();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        };
        for (k, m) in [(Key::V, ctrl), (Key::Insert, Modifiers::SHIFT)] {
            fx.drv.key(&mut fx.b, k, m);
            assert_eq!(fx.ed_bytes(), before, "{name} {k:?}");
            assert!(
                fx.ed_said()
                    .contains("the terminal's paste: ⌘V / Ctrl+Shift+V"),
                "{}",
                fx.ed_said()
            );
        }
        fx.ed_pass(vec![Event::Paste("a\nb".into())]);
        fx.drv.idle(&mut fx.b, 1);
        assert_eq!(fx.ed_bytes(), want, "{name}");
        fx.drv.key(&mut fx.b, Key::Z, command(false));
        assert_eq!(fx.ed_bytes(), before, "{name}: one undo step");
        fx.key(Key::Escape);
        fx.settle();
    }
}

// ---------------------------------------------------------------------------------------------
// Saving.

/// ES-1's view half (§9.3, E38): edit, F2 → the file holds it and the editor is clean, the
/// column re-lists it (`FilesChanged`); Esc → the preview, made again, shows the saved text; F4
/// then F4 → the viewer on the saved bytes.
#[test]
fn es1_a_save_lands_and_the_views_follow() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("한글 ");
    fx.key(Key::F2);
    fx.ed_quiet();
    let path = format!("{}/notes.txt", fx.root);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "한글 plain notes\n"
    );
    assert!(fx.ed().view.editor().buffer().is_saved());
    assert_eq!(
        backups(&fx),
        1,
        "the session's first Save backs the original up"
    );
    fx.settle();
    let listed = fx.b.panels[fx.b.active]
        .entries
        .iter()
        .find(|e| e.name == "notes.txt")
        .map(|e| e.size);
    assert_eq!(
        listed,
        Some("한글 plain notes\n".len() as u64),
        "the column re-listed"
    );
    // A second Save: no second backup.
    fx.typed("x");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert_eq!(backups(&fx), 1);
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, REST);
    fx.settle();
    assert!(
        fx.drv.find_text("한글 xplain notes").is_some()
            || fx
                .drv
                .texts()
                .iter()
                .any(|(_, _, t)| t.contains("xplain notes")),
        "the preview shows the saved text"
    );
    // F4 then F4: the viewer on the saved bytes.
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    fx.key(Key::F4);
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    assert!(fx
        .drv
        .texts()
        .iter()
        .any(|(_, _, t)| t.contains("xplain notes")));
}

/// ES-4 (§9.4, E30): the editor's own Save makes no `changed on disk` line; in the Dir tab on
/// the edited file Del then Enter, and Shift+Del then Enter, delete nothing and say why; Shift+F8
/// then Tab, Enter deletes it (for good, nothing in this machine's Trash) — the editor stays with its text and the `deleted on disk` line, and F2
/// then opens the conflict dialog without Overwrite.
#[test]
fn es4_sopens_own_changes() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("x");
    fx.key(Key::F2);
    fx.settle();
    assert!(
        !fx.ed_said().contains("changed on disk"),
        "{}",
        fx.ed_said()
    );
    let path = format!("{}/notes.txt", fx.root);
    fx.key(Key::F6);
    let at = fx.b.panels[fx.b.active]
        .entries
        .iter()
        .position(|e| e.name == "notes.txt")
        .unwrap();
    fx.b.panels[fx.b.active].highlight = at;
    for m in [Modifiers::NONE, Modifiers::SHIFT] {
        fx.drv.key(&mut fx.b, Key::Delete, m);
        fx.ed_wait(|b| !b.ops.checking_trash());
        assert!(
            fx.drv
                .texts()
                .iter()
                .any(|(_, _, t)| t.contains("is open in the editor — Enter cancels")),
            "{m:?}: the hint"
        );
        fx.key(Key::Enter);
        fx.settle();
        assert!(Path::new(&path).exists(), "{m:?}: nothing deleted");
    }
    // Shift+F8: deleted for good, nothing in this machine's Trash.
    fx.drv.key(&mut fx.b, Key::F8, Modifiers::SHIFT);
    fx.ed_wait(|b| !b.ops.checking_trash());
    fx.key(Key::Tab);
    fx.key(Key::Enter);
    fx.ed_wait(|b| !b.ops.busy() && b.listing.is_empty());
    assert!(!Path::new(&path).exists(), "Tab, then Enter, deletes");
    assert!(fx.b.editing.is_some(), "the editor stays");
    fx.key(Key::F6);
    assert!(
        fx.ed_said().contains("was deleted on disk"),
        "{}",
        fx.ed_said()
    );
    fx.typed("y");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(fx.ed().view.asking(), "the conflict dialog");
    assert!(
        fx.drv
            .texts()
            .iter()
            .all(|(_, _, t)| !t.contains("Overwrite")),
        "no Overwrite"
    );
}

// ---------------------------------------------------------------------------------------------
// The switch.

/// EW-1 (one process, 10 §7.2): the browser moves to the other backend as it is — the editor
/// with its unsaved edit, its caret and its column — and its keys become that backend's (a
/// terminal's Ctrl+S asks first, the window's saves); a Save there lands, and back, the editor
/// is clean on the saved text.
#[test]
fn ew1_one_process_carries_the_unsaved_edits() {
    let mut fx = fixture();
    crate::gui::mark_terminal(&fx.drv.ctx);
    fx.ed_open("notes.txt");
    fx.typed("x");
    assert_eq!(fx.ed().backend, Backend::Terminal);
    let ctrl_s = || press(Key::S, command(false));
    fx.ed_pass(vec![ctrl_s()]);
    fx.drv.idle(&mut fx.b, 1);
    assert!(
        fx.ed_said().starts_with(" Save over notes.txt?"),
        "{}",
        fx.ed_said()
    );
    fx.key(Key::Escape);
    // The window: the same browser on another context.
    let mut window = Driver::new(1000.0, 700.0);
    window.idle(&mut fx.b, 3);
    assert_eq!(fx.ed().backend, Backend::Window);
    assert!(!fx.ed().view.editor().buffer().is_saved(), "unsaved, kept");
    assert_eq!(fx.ed_bytes(), b"xplain notes\n");
    assert_eq!(fx.ed().view.editor().caret(), 1, "the caret");
    window.frame(&mut fx.b, vec![ctrl_s()], command(false));
    window.idle(&mut fx.b, 2);
    // The Save runs on the editor's worker (ED-progress): waited for.
    window.until(&mut fx.b, 20, |b| b.ready());
    let path = format!("{}/notes.txt", fx.root);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"xplain notes\n",
        "saved in the window"
    );
    // Back in the terminal: clean, the saved text.
    fx.drv.idle(&mut fx.b, 3);
    assert_eq!(fx.ed().backend, Backend::Terminal);
    assert!(fx.ed().view.editor().buffer().is_saved());
}

/// EW-2 (10 §7.4, T30): to another machine with unsaved edits the question asks first, naming the
/// editor's file — Cancel stays; once saved the switch goes and the state carries the editor at
/// its caret, the panels as they are under it.
#[test]
fn ew2_across_machines_the_question_asks_first() {
    let mut fx = fixture();
    let alpha = format!("{}/alpha", fx.root);
    fx.b.list(Some(1), alpha.clone(), None, None);
    fx.settle();
    fx.ed_open("notes.txt");
    fx.typed("ab");
    assert_eq!(fx.b.before_switch("HOST"), Before::Held);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.switch_asking(), "the question");
    let asked = fx
        .drv
        .texts()
        .into_iter()
        .map(|(_, _, t)| t)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        asked.contains("before switching to HOST?") && asked.contains("notes.txt"),
        "{asked}"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(
        fx.b.editing.is_some() && !fx.ed().view.editor().buffer().is_saved(),
        "stays"
    );
    fx.key(Key::F2);
    fx.ed_quiet();
    assert_eq!(fx.b.before_switch("HOST"), Before::Go);
    let state = fx.b.take_state(&fx.drv.ctx);
    let e = state.editor.as_ref().expect("the editor");
    assert_eq!(
        (e.file.as_str(), e.caret),
        (format!("{}/notes.txt", fx.root).as_str(), 2)
    );
    assert_eq!(
        (state.active, state.panels[1].folder.as_str()),
        (0, alpha.as_str()),
        "unswapped"
    );
    // HOST gives it to a browser of its own: the editor opens on the file at the caret.
    let mut there = fixture_with(None, local_connect(), None);
    let mut given = state.clone();
    given.panels[0].folder.clone_from(&there.root);
    given.panels[1].folder.clone_from(&there.root);
    given.editor.as_mut().unwrap().file = format!("{}/notes.txt", there.root);
    let mut fresh = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: there.root.clone(),
        cache: there.cache.clone(),
        state_dir: there.cache.join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: None,
    });
    fresh.give_state(given).expect("given");
    there
        .drv
        .until(&mut fresh, 20, |b| b.editing.is_some() && b.ready());
    let e = fresh.editing.as_ref().expect("the editor on HOST");
    assert_eq!(e.view.editor().caret(), 2);
}

/// The files under `dir`, whatever their depth.
fn files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map_or(Vec::new(), |entries| {
        entries
            .flatten()
            .flat_map(|e| match e.file_type().is_ok_and(|t| t.is_dir()) {
                true => files(&e.path()),
                false => vec![e.path()],
            })
            .collect()
    })
}

/// ES-7 (§9.2, E23): two xtools windows edit one file; the first Save lands; the second finds
/// the first's version — the conflict dialog, on Cancel — and Overwrite there backs that version
/// up before it writes its own.
#[test]
fn es7_two_editors_on_one_file() {
    let mut fx = fixture();
    let path = format!("{}/notes.txt", fx.root);
    let mut drv = Driver::new(1000.0, 700.0);
    let cache = fx.cache.join("second");
    let mut two = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: fx.root.clone(),
        cache: cache.clone(),
        state_dir: fx.cache.join("second-state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: None,
    });
    drv.until(&mut two, 20, |b| b.ready());
    fx.ed_open("notes.txt");
    let at = (two.panels[0].entries.iter())
        .position(|e| e.name == "notes.txt")
        .unwrap();
    two.panels[0].highlight = at;
    drv.idle(&mut two, REST);
    drv.until(&mut two, 20, |b| b.ready());
    drv.key(&mut two, Key::F4, Modifiers::NONE);
    drv.until(&mut two, 20, |b| b.editing.is_some() && b.ready());
    fx.typed("one ");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one plain notes\n");
    drv.frame(&mut two, vec![Event::Text("two ".into())], Modifiers::NONE);
    drv.key(&mut two, Key::F2, Modifiers::NONE);
    drv.until(&mut two, 20, |b| b.ready());
    assert!(
        two.editing.as_ref().unwrap().view.asking(),
        "the conflict dialog"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "one plain notes\n",
        "nothing over it"
    );
    // Enter is Cancel (E6); then ← ← to Overwrite (Reload · Overwrite · Save As… · Cancel).
    drv.key(&mut two, Key::Enter, Modifiers::NONE);
    drv.idle(&mut two, 2);
    assert!(!two.editing.as_ref().unwrap().view.asking());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one plain notes\n");
    drv.key(&mut two, Key::F2, Modifiers::NONE);
    drv.until(&mut two, 20, |b| b.ready());
    for _ in 0..2 {
        drv.key(&mut two, Key::ArrowLeft, Modifiers::NONE);
    }
    drv.key(&mut two, Key::Enter, Modifiers::NONE);
    drv.until(&mut two, 20, |b| b.ready());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "two plain notes\n",
        "Overwrite"
    );
    let kept = (files(&cache.join(".backup")).into_iter())
        .any(|f| std::fs::read(&f).is_ok_and(|b| b == b"one plain notes\n"));
    assert!(kept, "the first window's version is in the backup folder");
}

/// 12 §15's receipt hooks: `edit=NAME` opens that entry in the editor as F4 does, once listed,
/// at `at=`'s byte, on `tab=git`'s tab; `exit=editor` ends xtools when it closes.
#[test]
fn receipt_hooks_edit_tab_and_exit() {
    let state = crate::gui::State::parse("edit=notes.txt;at=6;tab=git;exit=editor").unwrap();
    assert_eq!(state.edit.as_deref(), Some("notes.txt"));
    assert!(state.tab_git && state.exit_editor);
    assert!(crate::gui::State::parse("exit=viewer").is_err());
    assert!(crate::gui::State::parse("edit=").is_err());
    let mut fx = fixture();
    fx.b.scripted(&state);
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    let e = fx.ed();
    assert_eq!((e.name.as_str(), e.view.editor().caret()), ("notes.txt", 6));
    assert_eq!(e.layout.tab, view::Tab::Git);
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.drv.closed(), "exit=editor: xtools ends with the editor");
}

/// EL-2's refusals from a viewer (12 §6.2): F4 in the hex viewer of a binary says so and the
/// viewer stays; and a viewer over the editor (as the Git tab's diff opens one, 03 §6.2) has the
/// keys — Esc closes it and the editor is there again, its edit kept.
#[test]
fn el2_f4_in_a_viewer_and_a_viewer_over_the_editor() {
    let mut fx = fixture();
    fx.open("data.bin");
    fx.key(Key::F4);
    fx.drv.idle(&mut fx.b, 2);
    assert!(
        fx.b.viewer.is_some() && fx.b.ed.reading.is_none(),
        "the viewer stays"
    );
    assert!(
        fx.b.status_line().text.starts_with("data.bin is not text"),
        "{}",
        fx.b.status_line().text
    );
    fx.key(Key::Escape);
    fx.settle();
    fx.ed_open("notes.txt");
    fx.typed("x");
    let ctx = fx.drv.ctx.clone();
    let other = format!("{}/zeta.md", fx.root);
    fx.b.start_open(&ctx, other, "zeta.md".into());
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    assert!(
        fx.drv.find_text("# zeta").is_some()
            || fx.drv.texts().iter().any(|(_, _, t)| t.contains("zeta"))
    );
    fx.key(Key::Escape);
    fx.ed_wait(|b| b.viewer.is_none());
    assert!(fx.b.editing.is_some(), "the editor again");
    assert_eq!(fx.ed_bytes(), b"xplain notes\n", "its edit kept");
}

/// The keys of the pass F4 starts the read in, and of the passes until it lands, are held: F4,
/// a letter and Del in one pass open the editor and nothing else — no jump, no delete dialog.
#[test]
fn el2_keys_while_the_read_is_on_its_way_are_held() {
    let mut fx = fixture();
    fx.ed_bar_on("notes.txt");
    fx.ed_pass(vec![
        press(Key::F4, Modifiers::NONE),
        press(Key::Z, Modifiers::NONE),
        Event::Text("z".into()),
        press(Key::Delete, Modifiers::NONE),
    ]);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(!fx.b.ops.holds_keyboard(), "no delete dialog");
    assert_eq!(fx.ed().name, "notes.txt");
    assert_eq!(
        fx.b.panels[fx.b.active].current().map(|e| e.name.as_str()),
        Some("notes.txt")
    );
}

/// ES-4 and ES-1 through a linked folder (macOS's `/tmp` is `/private/tmp`): the browser's
/// names, not the read's real path, are what the editor checks — Del then Enter on the edited
/// file deletes nothing, and a Save re-lists the folder the panel shows.
#[test]
fn es4_through_a_linked_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let real = std::fs::canonicalize(tmp.path()).unwrap().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("notes.txt"), "plain notes\n").unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let root = link.to_str().unwrap().to_string();
    let launched: Launched = Arc::default();
    let b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: root.clone(),
        cache: tmp.path().join("cache"),
        state_dir: tmp.path().join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: None,
    });
    let mut fx = Fx {
        _tmp: tmp,
        root: root.clone(),
        cache: link.join("../cache"),
        drv: Driver::new(1000.0, 700.0),
        b,
        launched,
    };
    fx.settle();
    fx.ed_open("notes.txt");
    assert_eq!(
        fx.ed().abs,
        format!("{root}/notes.txt"),
        "the browser's path"
    );
    fx.typed("x");
    fx.key(Key::F2);
    fx.settle();
    let size = (fx.b.panels[fx.b.active].entries.iter())
        .find(|e| e.name == "notes.txt")
        .map(|e| e.size);
    assert_eq!(size, Some(13), "the panel's folder re-listed");
    fx.key(Key::F6);
    let at = (fx.b.panels[fx.b.active].entries.iter())
        .position(|e| e.name == "notes.txt")
        .unwrap();
    fx.b.panels[fx.b.active].highlight = at;
    fx.key(Key::Delete);
    fx.ed_wait(|b| !b.ops.checking_trash());
    fx.key(Key::Enter);
    fx.settle();
    assert!(
        real.join("notes.txt").exists(),
        "Enter cancels on the edited file"
    );
}

/// EG-1's layout part and EL-6 in a work tree (E27, E40): the Git tab is the repository's git
/// panel in the column — its rows inside the column's cells — with the keyboard there; F4 on its
/// commit row is the top level in VS Code / Zed; Ctrl/⌘+Shift+G gives it the whole area and
/// back, the editor kept underneath; Tab to the Dir tab, Esc to the editor; and Esc out of the
/// editor gives `git_wide` back as it was.
#[test]
fn eg1_el6_the_git_tab_is_the_repositorys_panel() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    g.fx.ed_open("b.txt");
    let top = g.top();
    assert_eq!(
        g.fx.ed().layout.repo.as_deref(),
        Some(top.as_str()),
        "the file's repository"
    );
    g.key(Key::F6);
    g.key(Key::Tab);
    g.until("the Git tab's panel", |b| {
        b.git_focused()
            .is_some_and(|i| !b.git.panels[i].view.rows().is_empty())
    });
    g.settle();
    assert_eq!(g.shown(), [g.git(), view::Content::Editor]);
    // Its rows stand inside the column (37 cells of a 125-cell window).
    let column = f32::from(view::column_width(125)) * 8.0;
    let rows = g.fx.drv.texts_starting_with("third");
    assert!(!rows.is_empty(), "the graph's subjects");
    assert!(
        rows.iter().all(|(r, _)| r.right() <= column + 0.5),
        "{rows:?}"
    );
    // F4 on a commit row: the top level in VS Code / Zed.
    g.bar_to("third");
    g.key(Key::F4);
    g.until("the launch", |b| b.launches.is_empty());
    assert_eq!(
        g.fx.launched.lock().unwrap().last(),
        Some(&(top.clone(), true))
    );
    // Shift+F4 in the Git tab: the same in VS Code / Zed.
    g.fx.launched.lock().unwrap().clear();
    g.with(Key::F4, Modifiers::SHIFT);
    g.until("the launch", |b| b.launches.is_empty());
    assert_eq!(
        g.fx.launched.lock().unwrap().last(),
        Some(&(top.clone(), true))
    );
    // Wide and back.
    g.with(Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
    g.settle();
    assert_eq!(
        g.shown(),
        [g.git(), g.git()],
        "the Git tab over the whole area"
    );
    g.with(Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
    g.settle();
    assert_eq!(g.shown(), [g.git(), view::Content::Editor]);
    // Tab: the Dir tab; Esc: the editor; Esc again: out, the sides as before.
    g.key(Key::Tab);
    assert_eq!(g.fx.ed().layout.tab, view::Tab::Dir);
    g.key(Key::Escape);
    assert_eq!(g.fx.ed().focus, Focus::Text);
    g.key(Key::Escape);
    g.settle();
    assert!(g.fx.b.editing.is_none());
    assert_eq!(g.shown()[1], view::Content::Preview(format!("{top}/b.txt")));
}

/// EW-2's Save from the column (10 §7.4): with the column holding the keyboard, the question's
/// Save saves the editor's file (not the column's F5, which is empty there), and the switch then
/// goes.
#[test]
fn ew2_the_questions_save_saves_the_editor_from_the_column() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("ab");
    fx.key(Key::F6);
    assert_eq!(fx.ed().focus, Focus::Column);
    assert_eq!(fx.b.before_switch("HOST"), Before::Held);
    fx.drv.idle(&mut fx.b, 2);
    fx.drv.click_text(&mut fx.b, "[ Save ]");
    fx.ed_quiet();
    let path = format!("{}/notes.txt", fx.root);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "abplain notes\n");
    assert!(
        !fx.b.ops.holds_keyboard(),
        "no Make folder from a played F7"
    );
    assert!(fx.b.switch_due(), "the switch is due once the Save landed");
}

/// E5 at the editor's first pass: the keys of the pass the read lands in were pressed at the
/// list's screen, and the hook made Cmd/Ctrl+5 an F5 there with no editor to say otherwise —
/// none of them is the editor's: nothing typed, nothing saved, no backup.
#[test]
fn ek3_the_pass_the_read_lands_in_gives_the_editor_no_key() {
    let mut fx = fixture();
    fx.ed_bar_on("notes.txt");
    // F4 in one pass, and no pass after it until the worker has sent its read.
    fx.ed_pass(vec![press(Key::F4, Modifiers::NONE)]);
    assert!(fx.b.ed.reading.is_some(), "the read is on its way");
    let t = std::time::Instant::now();
    while !fx
        .b
        .ed
        .reading
        .as_ref()
        .is_some_and(|r| r.done.load(Ordering::Relaxed))
    {
        assert!(t.elapsed() < Duration::from_secs(20), "the read landed");
        std::thread::sleep(Duration::from_millis(2));
    }
    let path = format!("{}/notes.txt", fx.root);
    let before = std::fs::read(&path).unwrap();
    let cmd5 = press(Key::Num5, command(false));
    fx.ed_pass(vec![Event::Text("x".into()), cmd5]);
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.b.editing.is_some(), "the editor opened in that pass");
    assert_eq!(fx.ed_bytes(), before, "nothing typed");
    assert_eq!(std::fs::read(&path).unwrap(), before, "nothing saved");
    assert_eq!(backups(&fx), 0);
}

/// Bursts (several events in one pass, BRIEF-common): an Esc that opens the close prompt and an
/// Enter after it in the same pass keep the edit (Enter is the prompt's Cancel); Ctrl+K and S in
/// one pass save once; F10, F and S in one pass save once (the File menu's Save).
#[test]
fn ek3_bursts_in_one_pass() {
    let mut fx = fixture();
    let path = format!("{}/notes.txt", fx.root);
    fx.ed_open("notes.txt");
    let none = Modifiers::NONE;
    fx.ed_pass(vec![
        Event::Text("x".into()),
        press(Key::Escape, none),
        press(Key::Enter, none),
    ]);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_some(), "still editing");
    assert_eq!(fx.ed_bytes(), b"xplain notes\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    if fx.ed().view.asking() {
        fx.key(Key::Escape);
    }
    let ctrl_k = press(Key::K, command(false));
    fx.ed_pass(vec![ctrl_k, press(Key::S, none), Event::Text("s".into())]);
    fx.ed_quiet();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "xplain notes\n",
        "^K S saved"
    );
    assert_eq!(backups(&fx), 1);
    fx.typed("y");
    fx.ed_pass(vec![
        press(Key::F10, none),
        press(Key::F, none),
        Event::Text("f".into()),
        press(Key::S, none),
        Event::Text("s".into()),
    ]);
    fx.ed_quiet();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "xyplain notes\n",
        "F10 F S saved"
    );
    assert!(fx.ed().view.editor().buffer().is_saved());
}

/// A remote folder (the browser posing as host `box` over this machine's disk): F4 reads the
/// file over a connection of its own, F2 saves it by the remote route, the folder re-lists, Esc
/// gives the list and the preview back.
#[test]
fn es1_a_remote_file_reads_saves_and_comes_back() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    fx.ed_open("notes.txt");
    fx.typed("r");
    fx.key(Key::F2);
    fx.ed_quiet();
    let path = format!("{}/notes.txt", fx.root);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "rplain notes\n");
    assert!(
        fx.ed().view.editor().buffer().is_saved(),
        "{}",
        fx.ed_said()
    );
    assert!(fx.ed_said().contains("saved box:"), "{}", fx.ed_said());
    fx.settle();
    let size = (fx.b.panels[fx.b.active].entries.iter())
        .find(|e| e.name == "notes.txt")
        .map(|e| e.size);
    assert_eq!(size, Some(13));
    fx.key(Key::Escape);
    fx.settle();
    assert!(fx.b.editing.is_none());
}

/// Shift+F4 in the git panel (12 E3): what F4 opens there, in VS Code / Zed — the top level
/// on a commit row.
#[test]
fn shift_f4_in_the_git_panel_is_vs_code() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    g.tab_into_git();
    g.bar_to("third");
    g.with(Key::F4, Modifiers::SHIFT);
    g.until("the launch", |b| b.launches.is_empty());
    let top = g.top();
    assert_eq!(g.fx.launched.lock().unwrap().last(), Some(&(top, true)));
    assert!(g.fx.b.editing.is_none());
}

// ---------------------------------------------------------------------------------------------
// The second cut: EL-4, EL-5, the small pieces, the remaining rows.

/// A terminal that sends nothing, `cols` × `rows`, never ambiguous-wide: a receipt run's.
struct Still((u16, u16));

impl crate::gui::term::Tty for Still {
    fn raw(&mut self, _on: bool) -> std::io::Result<()> {
        Ok(())
    }
    fn size(&mut self) -> std::io::Result<(u16, u16)> {
        Ok(self.0)
    }
    fn probe(&mut self) -> crate::gui::term::Probed {
        crate::gui::term::Probed {
            kitty: false,
            ambiguous: false,
            ..Default::default()
        }
    }
    fn drop_input(&mut self) {}
    fn next(&mut self, wait: Duration) -> std::io::Result<Option<crossterm::event::Event>> {
        std::thread::sleep(wait.min(Duration::from_millis(1)));
        Ok(None)
    }
    fn pending(&mut self) -> std::io::Result<bool> {
        Ok(false)
    }
    fn stopped(&self) -> Option<i32> {
        None
    }
}

/// The terminal's `SOPEN_CELLS` receipt of `b` on a `cols` × `rows` terminal, and the time of its
/// last pass.
fn terminal_receipt(b: Browser, cols: u16, rows: u16) -> (String, f64) {
    use crate::gui::term::{Backend, End, Receipt};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cells.txt");
    let ctx = egui::Context::default();
    chrome::install(&ctx);
    let mut t = Backend::new(Still((cols, rows)), std::io::sink(), ctx.clone(), true);
    t.offset = 1_000.0;
    t.receipt = Some(Receipt::new(path.clone(), Duration::from_secs(60)));
    let mut no_switch = |_: &mut Backend<Still, std::io::Sink>| -> std::io::Result<Option<String>> {
        panic!("no switch in this test")
    };
    let mut win = b;
    let end = t.run(&mut win, &mut no_switch).expect("the receipt");
    assert_eq!(end, End::Closed);
    let when = ctx.input(|i| i.time);
    (std::fs::read_to_string(&path).unwrap(), when)
}

/// The window's `SOPEN_CELLS` receipt of one more pass of `b` in `drv`'s context at `time`.
fn window_receipt(drv: &Driver, b: &mut Browser, cols: u16, rows: u16, time: f64) -> String {
    let size = egui::vec2(f32::from(cols) * 8.0, f32::from(rows) * 16.0);
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        time: Some(time),
        max_texture_side: Some(8192),
        focused: true,
        ..Default::default()
    };
    let mut pass = None;
    let mut out = drv.ctx.run_ui(raw, |ui| {
        cells::clear(ui.ctx());
        crate::gui::Window::ui(b, ui);
        pass = Some(crate::gui::term::keep_window_pass(ui.ctx()));
    });
    out.textures_delta.clear();
    crate::gui::term::window_receipt(&drv.ctx, &pass.expect("the pass ran"))
}

/// A browser on `root` (with `git`'s runner when given), its state `state`, keys `keys` played.
fn scripted_browser(
    root: &str,
    cache: PathBuf,
    git: Option<GitConnect>,
    state: &str,
    keys: Vec<Play>,
) -> Browser {
    let mut b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: root.to_string(),
        cache: cache.clone(),
        state_dir: cache.join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git,
    });
    b.scripted(&crate::gui::State::parse(state).unwrap());
    b.script.extend(keys);
    b
}

/// One screen of EL-4: its name, the folder, the git runner, the state and the keys.
type Case = (
    &'static str,
    String,
    Option<GitConnect>,
    &'static str,
    Vec<Play>,
);

/// EL-4 (10 TS-1 (a) and (c)): the editor's screen is the same cells in the terminal and in the
/// window — its Dir tab, its Git tab (in a work tree) and its File menu open — 160×40, the mode
/// button's place and the clock left out as both receipts leave them.
#[test]
fn el4_the_editor_is_the_same_cells_in_both_backends() {
    let (cols, rows) = (160u16, 40u16);
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("root");
    tree(&root);
    let root = root.to_str().unwrap().to_string();
    let menu = || {
        vec![
            Play::Key(Key::F10, Modifiers::NONE),
            Play::Typed(Key::F, "f".into()),
        ]
    };
    let mut cases: Vec<Case> = vec![
        ("Dir", root.clone(), None, "edit=main.rs", vec![]),
        ("File menu", root.clone(), None, "edit=main.rs", menu()),
    ];
    let repo = crate::git::history::fixture::git().map(|git| super::s2::small(&git));
    if let Some(repo) = &repo {
        let local = repo.local();
        let git: GitConnect = Arc::new(move || Ok(GitRunner::local(local.clone())));
        cases.push((
            "Git",
            repo.top().to_string(),
            Some(git),
            "edit=b.txt;tab=git",
            vec![],
        ));
    }
    for (n, (what, at, git, state, keys)) in cases.into_iter().enumerate() {
        let cache = |side: &str| tmp.path().join(format!("cache-{n}-{side}"));
        let tui = scripted_browser(&at, cache("t"), git.clone(), state, keys.clone());
        let (terminal, when) = terminal_receipt(tui, cols, rows);
        let mut win = scripted_browser(&at, cache("w"), git, state, keys);
        let mut drv = Driver::new(f32::from(cols) * 8.0, f32::from(rows) * 16.0);
        drv.until(&mut win, 30, |b| b.ready() && b.editing.is_some());
        drv.idle(&mut win, 3);
        drv.until(&mut win, 30, |b| b.ready());
        let window = window_receipt(&drv, &mut win, cols, rows, when);
        assert!(terminal.contains("[■]"), "{what}: the editor\n{terminal}");
        match what {
            "Dir" => assert!(terminal.contains("┌[Dir]─Git─"), "{terminal}"),
            "Git" => assert!(terminal.contains("─Dir─[Git]"), "{terminal}"),
            _ => assert!(
                terminal.contains("Save as") && terminal.contains("Reload"),
                "{terminal}"
            ),
        }
        assert_eq!(
            terminal, window,
            "{what}: the terminal's cells and the window's"
        );
    }
}

/// EL-5 (E18): F4 on a 6 MiB UTF-8 Rust file changes no colour — every text cell on screen of
/// the preview's lines has the same foreground in the editor.
#[test]
fn el5_f4_changes_no_colour() {
    let mut fx = fixture();
    let mut text = String::new();
    let mut i = 0;
    while text.len() < 6 << 20 {
        text.push_str(&format!(
            "fn f{i:06}(x: u32) -> u32 {{ let s = \"s{i}\"; x + {i} }} // n{i}\n"
        ));
        i += 1;
    }
    std::fs::write(format!("{}/big.rs", fx.root), &text).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.ed_bar_on("big.rs");
    fx.drv.until(&mut fx.b, 30, |b| b.ready());
    fx.drv.idle(&mut fx.b, 3);
    let grid = Grid::over(fx.drv.ctx.content_rect());
    let colours = |fx: &Fx| -> HashMap<String, Vec<(char, ratatui_core::style::Color)>> {
        let layers = cells::layers(&fx.drv.ctx);
        let screen = crate::gui::term::compose(&fx.drv.ctx, &layers, grid.cols, grid.rows);
        let mut out = HashMap::new();
        for y in 0..grid.rows {
            let (row, at) = cells::row_text(&screen.buf, y);
            let Some(start) = row.find("fn f") else {
                continue;
            };
            let first = row[..start].chars().count();
            let line: String = row[start..]
                .chars()
                .take_while(|c| *c != '│' && *c != '║')
                .collect();
            let line = line.trim_end().to_string();
            let key = line.split('(').next().unwrap_or_default().to_string();
            let cells: Vec<(char, ratatui_core::style::Color)> = (line.chars().enumerate())
                .map(|(k, c)| (c, screen.buf[(at[first + k], y)].fg))
                .collect();
            out.insert(key, cells);
        }
        out
    };
    let before = colours(&fx);
    assert!(before.len() > 10, "the preview's lines: {}", before.len());
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    fx.drv.idle(&mut fx.b, 3);
    let after = colours(&fx);
    let mut compared = 0;
    for (key, cells) in &after {
        let Some(was) = before.get(key) else {
            continue;
        };
        // The cells both show (a side's edge or scroll bar cuts a line where it does).
        let n = (cells.iter().zip(was))
            .take_while(|(a, b)| a.0 == b.0)
            .count();
        assert!(n >= 30, "{key}: {n} cells in common");
        assert_eq!(&cells[..n], &was[..n], "{key}: the same colours");
        // Highlighted on both sides: a line of one colour would match a plain one.
        let mut colours: Vec<_> = cells[..n].iter().map(|c| c.1).collect();
        colours.dedup();
        colours.sort_by_key(|c| format!("{c:?}"));
        colours.dedup();
        assert!(colours.len() >= 2, "{key}: {colours:?}");
        compared += 1;
    }
    assert!(compared > 10, "{compared} lines compared");
}

/// E37 (12 §7.2) from a preview's F4: a BOM-less UTF-16LE file is `(guessed)` — F4 says so,
/// ASCII is typed with no question, the first `한` asks on Cancel, Enter types nothing, Type
/// types it and no second question comes.
#[test]
fn el2_a_guessed_encoding_asks_at_the_first_hangul() {
    let mut fx = fixture();
    let utf16: Vec<u8> = "hello world\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(format!("{}/wide.txt", fx.root), utf16).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.ed_open("wide.txt");
    assert!(
        fx.ed_said().contains("UTF-16LE (guessed)"),
        "{}",
        fx.ed_said()
    );
    fx.typed("a");
    assert!(!fx.ed().view.asking(), "ASCII asks nothing");
    fx.typed("한");
    assert!(fx.ed().view.asking(), "the question");
    fx.key(Key::Enter);
    assert!(!fx.ed().view.asking());
    let a: Vec<u8> = "ahello world\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(fx.ed_bytes(), a, "Enter: Cancel, nothing typed");
    fx.typed("한");
    assert!(fx.ed().view.asking());
    // Type: the button left of Cancel.
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    let typed: Vec<u8> = "a한hello world\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(fx.ed_bytes(), typed);
    fx.typed("한");
    assert!(!fx.ed().view.asking(), "once a file");
}

/// `close=ask` (12 §15) for the editor: once it is on screen and the keys are played, closing is
/// asked for — an edit the keys made brings up the close prompt; with none the window closes.
#[test]
fn receipt_hook_close_ask_for_the_editor() {
    let mut fx = fixture();
    let state = crate::gui::State::parse("edit=notes.txt;close=ask").unwrap();
    fx.b.scripted(&state);
    fx.b.script.push_back(Play::Text("x".into()));
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.ed_wait(|b| b.editing.as_ref().is_some_and(|e| e.view.asking()));
    assert!(fx.ed().view.asking(), "the close prompt over the edit");
    assert!(!fx.drv.closed());
    let mut clean = fixture();
    clean.b.scripted(&state);
    let root = clean.root.clone();
    clean.b.list(None, root, None, None);
    clean.ed_wait(|b| b.editing.is_none() && b.ed.reading.is_none() && !b.ed.close_ask);
    assert!(clean.drv.closed(), "a clean editor lets the window close");
}

/// 12 §6.2: F4 in the viewer of a file at a revision (03 §6.3) edits the working file, and Esc
/// gives that viewer back as it was — not the working file's.
#[test]
fn el2_esc_goes_back_to_the_revisions_viewer() {
    let mut fx = fixture();
    let copy = fx.cache.join("rev-notes.txt");
    std::fs::create_dir_all(&fx.cache).unwrap();
    std::fs::write(&copy, "an older version\n").unwrap();
    let ctx = fx.drv.ctx.clone();
    let read_only = ReadOnly {
        title: "notes.txt @ abc12345".into(),
        edit: format!("{}/notes.txt", fx.root),
    };
    fx.b.start_open_with(
        &ctx,
        copy.to_str().unwrap().to_string(),
        "notes.txt".into(),
        local_connect(),
        None,
        Some(read_only),
    );
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    assert!(fx
        .drv
        .texts()
        .iter()
        .any(|(_, _, t)| t.contains("an older version")));
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert_eq!(
        fx.ed().abs,
        format!("{}/notes.txt", fx.root),
        "the working file"
    );
    assert_eq!(fx.ed_bytes(), b"plain notes\n");
    fx.key(Key::Escape);
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    assert!(fx.b.editing.is_none());
    assert!(
        fx.drv
            .texts()
            .iter()
            .any(|(_, _, t)| t.contains("an older version")),
        "the revision's viewer as it was"
    );
}

/// EL-2's remaining rows (12 §6.2): F4 before the bar has rested edits the bar's file; F4 in
/// the Raw view (3) edits it too, Esc back to the viewer; F4 in the Hex view with unsaved hex
/// edits asks the hex window's prompt first, and Discard there opens the editor.
#[test]
fn el2_before_the_rest_from_raw_and_from_hex_with_edits() {
    let mut fx = fixture();
    fx.ed_bar_on("main.rs");
    // The bar moves to notes.txt and F4 at once, before 150 ms.
    fx.typed("n");
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert_eq!(fx.ed().name, "notes.txt");
    fx.key(Key::Escape);
    fx.settle();
    // The Raw view.
    fx.open("notes.txt");
    fx.drv.press_typed(&mut fx.b, Key::Num3, "3");
    fx.settle();
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert_eq!(fx.ed().name, "notes.txt");
    fx.key(Key::Escape);
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    fx.key(Key::Escape);
    fx.settle();
    // The Hex view, an edit, F4: its prompt first.
    fx.open("notes.txt");
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    fx.key(Key::Enter);
    fx.drv.press_typed(&mut fx.b, Key::Num4, "4");
    fx.drv.press_typed(&mut fx.b, Key::Num1, "1");
    fx.drv.idle(&mut fx.b, 2);
    fx.key(Key::F4);
    fx.drv.idle(&mut fx.b, 2);
    assert!(
        fx.b.viewer.is_some() && fx.b.editing.is_none(),
        "the hex window asks first"
    );
    assert!(
        fx.b.ed.after.is_some(),
        "F4 waits for the hex window's prompt"
    );
    fx.drv.click_text_on_top(&mut fx.b, "[ Discard ]");
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert_eq!(fx.ed_bytes(), b"plain notes\n", "the hex edit discarded");
}

/// EL-3's remaining Dir-tab rows (12 §6.3): F1 the list's help; Enter on a folder enters it;
/// F4 on a folder is VS Code / Zed; F5 nothing; F7 the make-folder dialog; a click on `[↕]` hides
/// the column, F6 shows it again.
#[test]
fn el3_the_dir_tabs_other_rows() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.key(Key::F6);
    fx.key(Key::F1);
    assert!(crate::gui::help::is_open(&fx.drv.ctx), "F1");
    fx.key(Key::Escape);
    let at = |fx: &Fx, name: &str| {
        (fx.b.panels[fx.b.active].entries.iter())
            .position(|e| e.name == name)
            .unwrap()
    };
    let alpha = at(&fx, "alpha");
    fx.b.panels[fx.b.active].highlight = alpha;
    fx.key(Key::F4);
    fx.ed_wait(|b| b.launches.is_empty());
    assert_eq!(
        fx.launched.lock().unwrap().last(),
        Some(&(format!("{}/alpha", fx.root), true))
    );
    fx.key(Key::F5);
    assert!(!fx.b.ops.holds_keyboard(), "F5: nothing");
    fx.key(Key::F7);
    assert!(fx.b.ops.holds_keyboard(), "F7: make a folder");
    fx.key(Key::Escape);
    fx.settle();
    fx.key(Key::Enter);
    fx.settle();
    assert_eq!(
        fx.b.panels[fx.b.active].dir,
        format!("{}/alpha", fx.root),
        "Enter on a folder"
    );
    assert!(fx.b.editing.is_some());
    // `[↕]`: the frame's button at its top right.
    let column = fx.ed_rows(125, 43);
    let x = column[1].chars().count() - 4;
    fx.drv
        .click(&mut fx.b, Pos2::new(x as f32 * 8.0 + 4.0, 16.0 + 8.0));
    fx.drv.idle(&mut fx.b, 2);
    assert!(!fx.ed().layout.column, "[↕] hides the column");
    fx.key(Key::F6);
    assert!(fx.ed().layout.column, "F6 shows it");
}

/// ES-4 in a work tree (§9.4, E30): a checkout of the edited file from the Git tab's repository
/// — a write that changes files, `GitEvent::WorkTreeChanged` — with a clean editor reads the
/// file again; with unsaved edits says so, and Save then opens the conflict dialog. Also the Git
/// tab's F2 (Reword) and F7 (Branch) open 03's dialogs, F9 does nothing.
#[test]
fn es4_a_checkout_from_the_git_tab() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    g.fx.ed_open("a.txt");
    assert_eq!(g.fx.ed_bytes(), b"one\nmore\nchanged\n");
    let top = g.top();
    let ctx = g.fx.drv.ctx.clone();
    g.repo.run(&["checkout", "--", "a.txt"]);
    let event = GitEvent::WorkTreeChanged {
        host: None,
        top: top.clone(),
    };
    g.fx.b.git_event(&ctx, event.clone());
    g.settle();
    assert_eq!(
        g.fx.ed_bytes(),
        b"one\nmore\n",
        "a clean editor reads it again"
    );
    g.fx.typed("x");
    g.repo.write("a.txt", "one\nmore\nagain\n");
    g.fx.b.git_event(&ctx, event);
    g.settle();
    assert!(
        g.fx.ed_said().contains("changed on disk — Save will ask"),
        "{}",
        g.fx.ed_said()
    );
    g.key(Key::F2);
    g.settle();
    assert!(g.fx.ed().view.asking(), "the conflict dialog");
    g.key(Key::Escape);
    g.idle(2);
    // The Git tab's own keys: F9 nothing, F7 Branch's dialog, F2 Reword's.
    g.key(Key::F6);
    g.key(Key::Tab);
    g.until("the Git tab", |b| b.git_focused().is_some());
    g.settle();
    g.bar_to("third");
    g.key(Key::F9);
    assert_eq!(g.fx.b.mode, view::Mode::Preview, "F9: nothing");
    g.key(Key::F7);
    g.settle();
    assert!(g.panel().view.dialog_up(), "F7: Branch's dialog");
    g.key(Key::Escape);
    g.settle();
    g.key(Key::F2);
    g.settle();
    assert!(g.panel().view.dialog_up(), "F2: Reword's dialog");
    // Esc: the innermost first — the dialog closes, the keyboard stays in the Git tab; F10 its
    // menu; Esc closes it; Esc again: the keyboard to the editor.
    g.key(Key::Escape);
    g.settle();
    assert!(!g.panel().view.dialog_up());
    assert_eq!(g.fx.ed().focus, Focus::Column);
    g.key(Key::F10);
    g.settle();
    assert!(g.panel().view.dialog_up(), "F10: the menu");
    g.key(Key::Escape);
    g.settle();
    assert!(!g.panel().view.dialog_up());
    g.key(Key::Escape);
    assert_eq!(g.fx.ed().focus, Focus::Text, "then the editor");
}

// ---------------------------------------------------------------------------------------------
// Round 1: the read, the sides, the rest.

/// How the stream of [`OddFs`]'s file reads once armed (12 §7.4, E14: the editor's whole read
/// is a stream's, so its transport is what misbehaves).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Odd {
    /// Every `fstat` and `stat` says 64 KiB more than the file holds: a file that grew while it
    /// was read.
    Grows,
    /// Each read's reply held [`OddRead::delay`]: a slow connection.
    Slow,
    /// A read's reply is an error: the connection dropped.
    Fails,
    /// Nothing past half the file comes back: a file that shrank while it was read.
    Shrinks,
    /// The stream as it is; but every upload, and every whole read (`read_to`), of the file waits
    /// between its chunks while [`OddRead::held`] is set — a server that has stopped answering —
    /// at most [`HOLD_MAX`], then gives up waiting ([`OddRead::gave_up`]: what a window that
    /// waited on it sees). An upload's stop is looked at while it waits.
    Held,
}

/// The longest an [`Odd::Held`] transfer waits: a window that waits on it shows as a pass that
/// took this long, and the hold as given up.
const HOLD_MAX: Duration = Duration::from_secs(6);

/// What an [`OddFs`]'s streams were told and did.
pub(super) struct OddRead {
    /// The file's name: a stream of a path ending in `/<name>` misbehaves.
    name: String,
    odd: Odd,
    /// Off until the bar has rested, so the listing and the preview read the disk.
    pub(super) armed: AtomicBool,
    /// Only reads at this offset or past it misbehave (0: every read), so a viewer's first
    /// screen comes before it.
    from: std::sync::atomic::AtomicU64,
    /// How long `Slow` holds each reply, in ms (50 unless a test sets it): a test that shows a
    /// read stops makes its slow part last well past the time it waits for the stop.
    delay: std::sync::atomic::AtomicU64,
    /// The bytes the stream's replies to reads from `from` on brought once armed.
    taken: std::sync::atomic::AtomicU64,
    /// Whole reads (`read_to`) of the file begun once armed: §9.4's look must make none.
    calls: std::sync::atomic::AtomicU64,
    /// [`Odd::Held`]: the file's transfers wait while it is set.
    pub(super) held: AtomicBool,
    /// The times a transfer of the file began to wait on [`OddRead::held`].
    pub(super) holds: std::sync::atomic::AtomicU64,
    /// A transfer waited [`HOLD_MAX`] and went on: whoever waited on it waited that long.
    pub(super) gave_up: AtomicBool,
    /// [`Odd::Held`]: a new connection waits while it is set (a server slow to answer the
    /// login), at most [`HOLD_MAX`].
    pub(super) connects_held: AtomicBool,
    /// The connections that began to wait on [`OddRead::connects_held`].
    pub(super) connect_holds: std::sync::atomic::AtomicU64,
    /// A temp or a link of a Save beside the file (`….sopen-…`) cannot be removed: the server
    /// refuses.
    refuse_removes: AtomicBool,
    /// [`Odd::Held`]: which transfers [`OddRead::held`] holds ([`HOLD_UPLOADS`],
    /// [`HOLD_READS`], [`HOLD_LINKS`]; both of the first two unless a test says otherwise).
    pub(super) what: std::sync::atomic::AtomicU8,
    /// The next upload of a Save's temp panics (a worker that panics mid-save, on purpose).
    pub(super) panic_upload: AtomicBool,
    /// The next rename of a Save's temp over the file panics (after the replace was decided).
    panic_rename: AtomicBool,
    /// The next removal of a Save's temp or link panics.
    panic_remove: AtomicBool,
    /// Every rename of a Save's temp over the file is refused (a status reply: nothing renamed).
    fail_rename: AtomicBool,
}

/// [`OddRead::what`]: uploads of a Save's temp.
pub(super) const HOLD_UPLOADS: u8 = 1;
/// [`OddRead::what`]: whole reads of the file.
pub(super) const HOLD_READS: u8 = 2;
/// [`OddRead::what`]: whole reads of a Save's link (`.<name>.sopen-prev-…`): its check after the
/// rename.
pub(super) const HOLD_LINKS: u8 = 4;

impl OddRead {
    /// [`Odd::Held`]: a transfer of kind `kind` waits while the hold is on, or until `stop` says
    /// so, at most [`HOLD_MAX`].
    fn hold(&self, kind: u8, stop: &dyn Fn() -> bool) {
        if self.odd != Odd::Held || !self.armed.load(Ordering::Relaxed) {
            return;
        }
        if self.what.load(Ordering::Relaxed) & kind == 0 {
            return;
        }
        if !self.held.load(Ordering::Relaxed) {
            return;
        }
        self.holds.fetch_add(1, Ordering::Relaxed);
        let t = std::time::Instant::now();
        while self.held.load(Ordering::Relaxed) && !stop() {
            if t.elapsed() > HOLD_MAX {
                self.gave_up.store(true, Ordering::Relaxed);
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// [`Odd::Held`]: a connection being made waits while connects are held, at most
    /// [`HOLD_MAX`].
    fn hold_connect(&self) {
        let on = self.odd == Odd::Held && self.armed.load(Ordering::Relaxed);
        if !on || !self.connects_held.load(Ordering::Relaxed) {
            return;
        }
        self.connect_holds.fetch_add(1, Ordering::Relaxed);
        let t = std::time::Instant::now();
        while self.connects_held.load(Ordering::Relaxed) {
            if t.elapsed() > HOLD_MAX {
                self.gave_up.store(true, Ordering::Relaxed);
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// `path` is the odd file.
    fn mine(&self, path: &str) -> bool {
        path.ends_with(&format!("/{}", self.name))
    }
}

/// What a whole read of the odd file, or of a Save's link, writes into: each chunk waits on the
/// hold first.
struct HeldOut<'a> {
    inner: &'a mut dyn Write,
    read: &'a OddRead,
    kind: u8,
}

impl Write for HeldOut<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.read.hold(self.kind, &|| false);
        self.inner.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// This machine's disk, but for the stream of one file once armed ([`OddRead`]).
struct OddFs {
    inner: Box<dyn RemoteFs + Send>,
    read: Arc<OddRead>,
}

/// A connect whose connections are [`OddFs`] over `name`, and what their streams do.
pub(super) fn odd_fs(name: &str, odd: Odd) -> (Connect, Arc<OddRead>) {
    let read = Arc::new(OddRead {
        name: name.to_string(),
        odd,
        armed: AtomicBool::new(false),
        from: Default::default(),
        delay: std::sync::atomic::AtomicU64::new(50),
        taken: Default::default(),
        calls: Default::default(),
        held: AtomicBool::new(false),
        holds: Default::default(),
        gave_up: AtomicBool::new(false),
        connects_held: AtomicBool::new(false),
        connect_holds: Default::default(),
        refuse_removes: AtomicBool::new(false),
        what: std::sync::atomic::AtomicU8::new(HOLD_UPLOADS | HOLD_READS),
        panic_upload: AtomicBool::new(false),
        panic_rename: AtomicBool::new(false),
        panic_remove: AtomicBool::new(false),
        fail_rename: AtomicBool::new(false),
    });
    let shared = read.clone();
    let connect: Connect = Arc::new(move || {
        shared.hold_connect();
        Ok(Box::new(OddFs {
            inner: Box::new(LocalFs::new()),
            read: shared.clone(),
        }) as Box<dyn RemoteFs + Send>)
    });
    (connect, read)
}

impl RemoteFs for OddFs {
    fn stat_opt(&mut self, path: &str) -> anyhow::Result<Option<Stat>> {
        self.inner.stat_opt(path)
    }
    fn lstat_opt(&mut self, path: &str) -> anyhow::Result<Option<Stat>> {
        self.inner.lstat_opt(path)
    }
    fn realpath(&mut self, path: &str) -> anyhow::Result<String> {
        self.inner.realpath(path)
    }
    fn read_head(&mut self, path: &str, max: usize) -> anyhow::Result<Vec<u8>> {
        self.inner.read_head(path, max)
    }
    fn list_dir(&mut self, path: &str) -> anyhow::Result<Vec<String>> {
        self.inner.list_dir(path)
    }
    fn list_entries(&mut self, path: &str) -> anyhow::Result<Vec<crate::remote::Entry>> {
        self.inner.list_entries(path)
    }
    fn read_to(
        &mut self,
        path: &str,
        out: &mut dyn Write,
        progress: &mut dyn FnMut(u64),
    ) -> anyhow::Result<u64> {
        let r = &self.read;
        if r.mine(path) && r.armed.load(Ordering::Relaxed) {
            r.calls.fetch_add(1, Ordering::Relaxed);
        }
        let link = path.contains(&format!("/.{}.sopen-prev-", r.name));
        if r.mine(path) || link {
            let kind = if link { HOLD_LINKS } else { HOLD_READS };
            let mut out = HeldOut {
                inner: out,
                read: r,
                kind,
            };
            return self.inner.read_to(path, &mut out, progress);
        }
        self.inner.read_to(path, out, progress)
    }
    fn create_from(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<crate::remote::Like>,
    ) -> std::result::Result<crate::remote::Uploaded, crate::remote::CreateError> {
        // A Save's temp beside the file (`.<name>.sopen-…`).
        if path.contains(".sopen-") {
            self.read.hold(HOLD_UPLOADS, &|| false);
        }
        self.inner.create_from(local, path, like)
    }
    fn create_from_stoppable(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<crate::remote::Like>,
        stop: &dyn Fn() -> bool,
    ) -> std::result::Result<crate::remote::Uploaded, crate::remote::CreateError> {
        let r = &self.read;
        // A Save's temp (`.notes.txt.sopen-…`) or Save copy's (`.notes.edited.txt.sopen-…`).
        let temp = path.contains(".sopen-");
        if temp && r.panic_upload.swap(false, Ordering::SeqCst) {
            panic!("a worker panics mid-save (on purpose)");
        }
        let between = || {
            if temp {
                r.hold(HOLD_UPLOADS, stop);
            }
            stop()
        };
        self.inner
            .create_from_stoppable(local, path, like, &between)
    }
    fn set_mode(&mut self, path: &str, mode: u32) -> anyhow::Result<()> {
        self.inner.set_mode(path, mode)
    }
    fn rename_over(&mut self, from: &str, to: &str) -> anyhow::Result<()> {
        if from.contains(".sopen-") {
            if self.read.panic_rename.swap(false, Ordering::SeqCst) {
                panic!("a worker panics at the rename (on purpose)");
            }
            if self.read.fail_rename.load(Ordering::SeqCst) {
                anyhow::bail!("cannot rename {from} to {to}: permission denied (a test's)");
            }
        }
        self.inner.rename_over(from, to)
    }
    fn link_new(&mut self, from: &str, to: &str) -> anyhow::Result<()> {
        self.inner.link_new(from, to)
    }
    fn remove(&mut self, path: &str) -> anyhow::Result<()> {
        if path.contains(".sopen-") && self.read.panic_remove.swap(false, Ordering::SeqCst) {
            panic!("a worker panics at a removal (on purpose)");
        }
        if self.read.refuse_removes.load(Ordering::Relaxed) && path.contains(".sopen-") {
            anyhow::bail!("cannot remove {path}: permission denied (a test's)");
        }
        self.inner.remove(path)
    }
    fn into_ranged(
        self: Box<Self>,
        path: &str,
    ) -> std::result::Result<Box<dyn crate::remote::Ranged>, crate::remote::Refused> {
        let read = self.read;
        match self.inner.into_ranged(path) {
            Ok(inner) => Ok(OddRanged::wrap(inner, read)),
            Err(refused) => Err(crate::remote::Refused {
                conn: Box::new(OddFs {
                    inner: refused.conn,
                    read,
                }),
                error: refused.error,
            }),
        }
    }
}

/// The transport of a stream over [`OddFs`]: its file's replies, once armed, as [`Odd`] says.
struct OddRanged {
    inner: Box<dyn crate::remote::Ranged>,
    read: Arc<OddRead>,
    /// The stream reads the odd file.
    mine: bool,
}

impl OddRanged {
    fn wrap(
        inner: Box<dyn crate::remote::Ranged>,
        read: Arc<OddRead>,
    ) -> Box<dyn crate::remote::Ranged> {
        let mine = inner.path().ends_with(&format!("/{}", read.name));
        Box::new(OddRanged { inner, read, mine })
    }
}

impl crate::remote::Ranged for OddRanged {
    fn path(&self) -> &str {
        self.inner.path()
    }
    fn opened(&self) -> Stat {
        self.inner.opened()
    }
    fn read(&mut self, off: u64, len: u32) -> crate::remote::Ticket {
        self.inner.read(off, len)
    }
    fn fstat(&mut self) -> crate::remote::Ticket {
        self.inner.fstat()
    }
    fn stat_path(&mut self) -> crate::remote::Ticket {
        self.inner.stat_path()
    }
    fn pending(&self) -> usize {
        self.inner.pending()
    }
    fn next(&mut self, timeout: Option<Duration>) -> Option<crate::remote::Completion> {
        use crate::remote::{Asked, Reply};
        let mut c = self.inner.next(timeout)?;
        let r = &self.read;
        if !self.mine || !r.armed.load(Ordering::Relaxed) {
            return Some(c);
        }
        let from = r.from.load(Ordering::Relaxed);
        let read_at = match c.asked {
            Asked::Read { off, .. } => Some(off),
            _ => None,
        };
        let odd_read = read_at.is_some_and(|off| off >= from);
        let half = self.inner.opened().size / 2;
        match (r.odd, &mut c.reply) {
            (Odd::Grows, Ok(Reply::Stat(Some(stat)))) => stat.size += 64 << 10,
            (Odd::Slow, Ok(Reply::Data(_))) if odd_read => {
                std::thread::sleep(Duration::from_millis(r.delay.load(Ordering::Relaxed)));
            }
            (Odd::Fails, Ok(Reply::Data(_))) if odd_read => {
                c.reply = Err(anyhow::anyhow!("the connection dropped"));
            }
            (Odd::Shrinks, Ok(Reply::Data(bytes))) => {
                let off = read_at.unwrap_or(0);
                let keep = half.saturating_sub(off).min(bytes.len() as u64) as usize;
                *bytes = bytes.slice(..keep);
            }
            _ => {}
        }
        if let Some(bytes) = c.data().filter(|_| odd_read) {
            r.taken.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        }
        Some(c)
    }
    fn waker(&self) -> crate::remote::Wake {
        self.inner.waker()
    }
    fn now(&self) -> std::time::Instant {
        self.inner.now()
    }
    fn reopen(
        self: Box<Self>,
        path: &str,
    ) -> std::result::Result<Box<dyn crate::remote::Ranged>, crate::remote::Refused> {
        let read = self.read;
        Ok(OddRanged::wrap(self.inner.reopen(path)?, read))
    }
    fn into_connection(self: Box<Self>) -> Box<dyn RemoteFs + Send> {
        Box::new(OddFs {
            inner: self.inner.into_connection(),
            read: self.read,
        })
    }
    fn close(self: Box<Self>) {
        self.inner.close()
    }
}

/// Whether the read the editor started sent its result (`done`, its worker's flag) within
/// `secs`: its worker needs no pass for it.
fn ed_done(done: &AtomicBool, secs: u64) -> bool {
    let t = std::time::Instant::now();
    while !done.load(Ordering::Relaxed) && t.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(5));
    }
    done.load(Ordering::Relaxed)
}

/// The read on its way: its worker's flag, sent with its result.
fn ed_reading_done(fx: &Fx) -> Arc<AtomicBool> {
    let reading = fx.b.ed.reading.as_ref().expect("a read on its way");
    reading.done.clone()
}

/// Passes until the stream's slow part has brought more than `past` bytes (at most 10 s): a read
/// on it is inside its slow reads, not before them.
fn ed_taken_past(fx: &mut Fx, odd: &OddRead, past: u64) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while odd.taken.load(Ordering::Relaxed) <= past && std::time::Instant::now() < deadline {
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        odd.taken.load(Ordering::Relaxed) > past,
        "the slow reads began"
    );
}

/// EL-2's refusals (12 §6.2, §7.4), a remote read that grows, with no preview (dual mode): the
/// stream's fences say the file is larger than the stat it opened at — the read says the file
/// changed, and nothing opens.
#[test]
fn el2_a_remote_read_that_grows_is_refused() {
    let (connect, odd) = odd_fs("notes.txt", Odd::Grows);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.settle();
    fx.key(Key::F9);
    fx.ed_bar_on("notes.txt");
    odd.armed.store(true, Ordering::Relaxed);
    fx.key(Key::F4);
    fx.ed_wait(|b| b.ed.reading.is_none());
    assert!(fx.b.editing.is_none(), "nothing opens");
    let said = fx.b.status_line().text;
    assert!(said.contains("changed while it was read"), "{said}");
}

/// EL-2 (12 §7.4): Esc while a remote read is slow on its way, with no preview (dual mode) —
/// nothing opens at once, the status row says so, and the read itself stops: within 2 s, where
/// the read would take 8 (32 replies of 64 KiB, 250 ms each).
#[test]
fn el2_esc_stops_a_slow_remote_read() {
    let (connect, odd) = odd_fs("big.txt", Odd::Slow);
    let mut fx = fixture_with(Some("box"), connect, None);
    let line = "a line of a big text file, read slowly\n";
    std::fs::write(
        format!("{}/big.txt", fx.root),
        line.repeat((2 << 20) / line.len()),
    )
    .unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.key(Key::F9);
    fx.ed_bar_on("big.txt");
    odd.delay.store(250, Ordering::Relaxed);
    odd.armed.store(true, Ordering::Relaxed);
    fx.key(Key::F4);
    ed_taken_past(&mut fx, &odd, 0);
    assert!(fx.b.ed.reading.is_some(), "on its way");
    let done = ed_reading_done(&fx);
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.ed.reading.is_none(), "Esc: nothing opens, at once");
    assert!(fx.b.editing.is_none());
    let said = fx.b.status_line().text;
    assert!(said.contains("cancelled; big.txt was not opened"), "{said}");
    assert!(ed_done(&done, 2), "the read stopped");
}

/// EK-3 (E31): in a terminal, a focus report or a resize while the column has the keyboard
/// reaches the editor's keys all the same — Shift known from kitty's Ctrl+Shift+Z is forgotten,
/// so Ctrl+S after F6 back is `^S`'s question, the file unchanged.
#[test]
fn ek3_a_focus_report_or_a_resize_in_the_column_reaches_the_keys() {
    let ctrl = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };
    let ctrl_shift = Modifiers {
        shift: true,
        ..ctrl
    };
    for resize in [true, false] {
        let mut fx = fixture();
        crate::gui::mark_terminal(&fx.drv.ctx);
        let path = format!("{}/notes.txt", fx.root);
        let before = std::fs::read(&path).unwrap();
        fx.ed_open("notes.txt");
        fx.typed("x");
        fx.ed_pass(vec![press(Key::Z, ctrl_shift)]);
        fx.key(Key::F6);
        assert_eq!(fx.ed().focus, Focus::Column);
        if resize {
            // There and back while the column has the keys: the size is as before.
            fx.drv.resize(800.0, 480.0);
            fx.drv.idle(&mut fx.b, 2);
            fx.drv.resize(1000.0, 700.0);
            fx.drv.idle(&mut fx.b, 2);
        } else {
            fx.ed_pass(vec![Event::WindowFocused(true)]);
        }
        fx.key(Key::F6);
        assert_eq!(fx.ed().focus, Focus::Text);
        fx.ed_pass(vec![press(Key::S, ctrl)]);
        fx.drv.idle(&mut fx.b, 2);
        let said = fx.ed_said();
        assert!(said.contains("Save over"), "resize {resize}: {said}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "resize {resize}");
    }
}

/// Waits until the details pane holds `file`.
fn ed_details(g: &mut super::s2::Gx, file: &str) {
    let top = g.top();
    let file = file.to_string();
    g.until("the details", |b| {
        let i = b.git.panel(&top).unwrap();
        (b.git.panels[i].last_details.as_ref())
            .is_some_and(|d| (d.groups.iter()).any(|gr| gr.files.iter().any(|f| f.path == file)))
    });
    g.settle();
}

/// The pane's bar to the file row `path`.
fn ed_pane_to(g: &mut super::s2::Gx, path: &str) {
    for _ in 0..30 {
        let on = g.panel().view.pane_file().map(|f| f.path.clone());
        if on.as_deref() == Some(path) {
            return;
        }
        g.key(Key::ArrowDown);
    }
    panic!("{path} not reached in the pane");
}

/// EL-3's Git tab (12 §6.3), Shift+F3 on an uncommitted file row — the working file itself:
/// the edited file gives the keyboard to the editor, another one leaves through the close
/// prompt; neither opens a viewer that edits over the editor.
#[test]
fn el3_the_git_tabs_working_file_goes_through_the_editor() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    g.fx.ed_open("a.txt");
    g.fx.typed("x");
    g.key(Key::F6);
    g.key(Key::Tab);
    g.until("the Git tab", |b| b.git_focused().is_some());
    g.settle();
    g.bar_to("Uncommitted changes (2)");
    g.key(Key::Enter);
    ed_details(&mut g, "a.txt");
    ed_pane_to(&mut g, "a.txt");
    g.with(Key::F3, Modifiers::SHIFT);
    g.settle();
    assert!(g.fx.b.viewer.is_none(), "no viewer over the editor");
    assert_eq!(g.fx.ed().focus, Focus::Text, "the editor has the keyboard");
    assert!(g.fx.ed_bytes().starts_with(b"x"), "its edit kept");
    g.key(Key::F6);
    g.until("the Git tab", |b| b.git_focused().is_some());
    ed_pane_to(&mut g, "u.txt");
    g.with(Key::F3, Modifiers::SHIFT);
    g.settle();
    assert!(g.fx.b.viewer.is_none(), "no viewer over the editor");
    assert!(g.fx.ed().view.asking(), "the close prompt first");
}

/// 07 §10 with a viewer over the editor: what a close or a switch would lose is the editor's
/// or that viewer's — a clean editor under a viewer with unsaved hex edits is unsaved, and the
/// question names the viewer's file.
#[test]
fn el2_a_viewer_over_a_clean_editor_holds_its_edits() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    let ctx = fx.drv.ctx.clone();
    let other = format!("{}/zeta.md", fx.root);
    fx.b.start_open(&ctx, other.clone(), "zeta.md".into());
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    fx.key(Key::Enter);
    fx.drv.press_typed(&mut fx.b, Key::Num4, "4");
    fx.drv.press_typed(&mut fx.b, Key::Num1, "1");
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.would_lose(), "the viewer's hex edit");
    assert_eq!(fx.b.unsaved_file(), Some(other));
}

/// EL-6 by its own route (E40): `git_wide` on in the git panel, F4 on the uncommitted row's
/// file, then the Dir tab — or the column hidden — and Esc out of the editor: the git panel has
/// the keyboard again and is wide.
#[test]
fn el6_the_real_route_gives_git_wide_back() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    for hide in [false, true] {
        let mut g = super::s2::Gx::new(super::s2::small(&git));
        g.wait_for_the_panel();
        g.tab_into_git();
        g.with(Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
        g.settle();
        assert!(g.fx.b.git.wide, "git_wide on");
        g.bar_to("Uncommitted changes (2)");
        g.key(Key::Enter);
        ed_details(&mut g, "a.txt");
        ed_pane_to(&mut g, "a.txt");
        g.key(Key::F4);
        g.fx.ed_wait(|b| b.editing.is_some() && b.ready());
        assert!(!g.fx.b.git.wide, "off under the editor");
        if hide {
            g.fx.b.editing.as_mut().unwrap().layout.column = false;
            g.idle(2);
        } else {
            g.key(Key::F6);
            g.key(Key::Tab);
            assert_eq!(g.fx.ed().layout.tab, view::Tab::Dir);
            g.key(Key::Escape);
            assert_eq!(g.fx.ed().focus, Focus::Text);
        }
        g.key(Key::Escape);
        g.settle();
        assert!(g.fx.b.editing.is_none());
        assert!(g.fx.b.git.wide, "hide {hide}: wide again");
        assert!(g.fx.b.git_focused().is_some(), "hide {hide}: the keyboard");
        assert_eq!(g.shown(), [g.git(), g.git()], "hide {hide}");
    }
}

/// A FIFO at `path`.
fn mkfifo(path: &str) {
    let c = std::ffi::CString::new(path).unwrap();
    assert_eq!(
        unsafe { libc::mkfifo(c.as_ptr(), 0o600) },
        0,
        "mkfifo {path}"
    );
}

/// Lets any read blocked in opening the FIFO at `path` go (a writer opens and closes it).
fn unblock(path: &str) {
    use std::os::unix::fs::OpenOptionsExt as _;
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path);
}

/// EL-2's refusals (12 §6.2): F4 on a FIFO — here, on a remote, and named by a v4 state in a
/// folder no panel lists (the read's own check, not the listing's) — is refused as not a regular
/// file before anything is opened; nothing waits on it.
#[test]
fn el2_a_fifo_is_not_a_regular_file() {
    for label in [None, Some("box")] {
        let mut fx = fixture_with(label, local_connect(), None);
        let pipe = format!("{}/pipe.txt", fx.root);
        mkfifo(&pipe);
        let root = fx.root.clone();
        fx.b.list(None, root, None, None);
        fx.settle();
        fx.select("pipe.txt");
        fx.key(Key::F4);
        let refused = |b: &Browser| b.ed.reading.is_none();
        let t = std::time::Instant::now();
        while !refused(&fx.b) && t.elapsed() < Duration::from_secs(3) {
            fx.drv.idle(&mut fx.b, 1);
        }
        let said = fx.b.status_line().text;
        unblock(&pipe);
        assert!(fx.b.editing.is_none(), "{label:?}");
        assert!(said.contains("not a regular file"), "{label:?}: {said}");
        // A v4 state's editor on one in a folder no panel lists: the read's own check.
        let hidden = format!("{}/alpha/pipe.txt", fx.root);
        mkfifo(&hidden);
        assert!(fx.b.panels.iter().all(|p| !p.dir.ends_with("/alpha")));
        let ctx = fx.drv.ctx.clone();
        let part = switch_state::EditorState {
            file: hidden.clone(),
            encoding: None,
            guessed: false,
            caret: 0,
            anchor: None,
            range: None,
            top: 0,
            ovr: false,
            tab: view::Tab::Dir,
            focus: switch_state::EditorFocus::Text,
            column: true,
            wide: false,
        };
        fx.b.give_editor(&ctx, part);
        let t = std::time::Instant::now();
        while !refused(&fx.b) && t.elapsed() < Duration::from_secs(3) {
            fx.drv.idle(&mut fx.b, 1);
        }
        let said = fx.b.status_line().text;
        unblock(&hidden);
        assert!(fx.b.editing.is_none(), "{label:?} v4");
        assert!(said.contains("not a regular file"), "{label:?} v4: {said}");
    }
}

/// ES-1 over a remote link (12 §9.1): F4 on a link to a file reads the file it names, and a
/// Save writes that file — the link stays a link.
#[test]
fn es1_a_remote_link_saves_to_its_file() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    let link = format!("{}/link.txt", fx.root);
    std::os::unix::fs::symlink("notes.txt", &link).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.ed_open("link.txt");
    assert_eq!(fx.ed().abs, link, "the browser's path");
    fx.typed("x");
    fx.key(Key::F2);
    fx.ed_quiet();
    let said = fx.ed_said();
    assert!(fx.ed().view.editor().buffer().is_saved(), "{said}");
    let file = format!("{}/notes.txt", fx.root);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "xplain notes\n");
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
}

/// 12 §6.2's last column, the read gone wrong: a remote read that fails after F4 closed the
/// Enter viewer gives that viewer back; Esc during a slow one too; and Esc during the read from
/// a revision's viewer gives the revision's viewer back, nothing left behind.
#[test]
fn el2_a_read_that_fails_or_is_cancelled_gives_the_viewer_back() {
    // Big enough that the slow read is still on its way when Esc comes (12 replies of 64 KiB
    // past the first screen, 50 ms each).
    let big = |fx: &mut Fx| {
        let line = "a line of notes\n";
        let path = format!("{}/notes.txt", fx.root);
        std::fs::write(path, line.repeat((1 << 20) / line.len())).unwrap();
        let root = fx.root.clone();
        fx.b.list(None, root, None, None);
        fx.settle();
    };
    for odd in [Odd::Fails, Odd::Slow] {
        let (connect, read) = odd_fs("notes.txt", odd);
        let mut fx = fixture_with(Some("box"), connect, None);
        big(&mut fx);
        // Past the viewer's first screen its stream misbehaves, so F4 never finds the file
        // cached whole (the read is on the viewer's stream, 12 E14, or a new one when that one
        // failed).
        read.from.store(256 << 10, Ordering::Relaxed);
        read.armed.store(true, Ordering::Relaxed);
        fx.open("notes.txt");
        fx.key(Key::F4);
        if odd == Odd::Slow {
            fx.drv.idle(&mut fx.b, 2);
            fx.key(Key::Escape);
        }
        fx.ed_wait(|b| b.ed.reading.is_none());
        fx.drv.idle(&mut fx.b, 2);
        assert!(fx.b.editing.is_none(), "{odd:?}");
        assert!(
            fx.b.viewer
                .as_ref()
                .is_some_and(|v| v.abs.ends_with("/notes.txt")),
            "{odd:?} {}: the viewer back",
            fx.b.status_line().text
        );
    }
    // A revision's viewer, its working file read slowly, Esc.
    let (connect, read) = odd_fs("notes.txt", Odd::Slow);
    let mut fx = fixture_with(Some("box"), connect, None);
    big(&mut fx);
    let copy = fx.cache.join("rev-notes.txt");
    std::fs::create_dir_all(&fx.cache).unwrap();
    std::fs::write(&copy, "an older version\n").unwrap();
    let ctx = fx.drv.ctx.clone();
    let read_only = ReadOnly {
        title: "notes.txt @ abc12345".into(),
        edit: format!("{}/notes.txt", fx.root),
    };
    let copy = copy.to_str().unwrap().to_string();
    let local = local_connect();
    fx.b.start_open_with(&ctx, copy, "notes.txt".into(), local, None, Some(read_only));
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    read.armed.store(true, Ordering::Relaxed);
    fx.key(Key::F4);
    assert!(
        fx.b.ed.reading.is_some() && fx.b.viewer.is_none(),
        "on its way"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_none() && fx.b.ed.reading.is_none());
    assert!(
        fx.b.viewer.as_ref().is_some_and(|v| v.views.read_only()),
        "the revision's viewer back"
    );
    fx.settle();
    let texts = fx.drv.texts();
    assert!(texts.iter().any(|(_, _, t)| t.contains("an older version")));
    assert!(fx.b.ed.behind.is_none(), "nothing kept behind");
}

/// ES-4 (§9.4, E30) by the file itself: a clean remote editor reads nothing after `FilesChanged`
/// and says Ctrl+R reads it again (no read on the window's thread); a local one in a work tree
/// reads it again after `WorkTreeChanged` while no panel lists the file's folder, and says the
/// undo history went.
#[test]
fn es4_the_look_stats_the_file_itself() {
    let (connect, read) = odd_fs("notes.txt", Odd::Fails);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.ed_open("notes.txt");
    read.armed.store(true, Ordering::Relaxed);
    let path = format!("{}/notes.txt", fx.root);
    std::fs::write(&path, "changed outside\n").unwrap();
    let ctx = fx.drv.ctx.clone();
    let dirs = vec![fx.root.clone()];
    fx.b.event(
        &ctx,
        BrowserEvent::FilesChanged {
            host: Some("box".into()),
            dirs,
        },
    );
    fx.settle();
    // A remote file is not read on the window's thread: the line says how to read it.
    assert_eq!(read.calls.load(Ordering::Relaxed), 0, "nothing read");
    assert_eq!(fx.ed_bytes(), b"plain notes\n", "the text as it was");
    let said = fx.ed_said();
    assert!(
        said.contains("notes.txt changed on disk — Ctrl+R reads it again"),
        "{said}"
    );
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::at(super::s2::small(&git), Some("sub"));
    g.fx.settle();
    g.fx.ed_open("s.txt");
    g.key(Key::F6);
    g.key(Key::Backspace);
    g.settle();
    let top = g.top();
    assert_eq!(
        g.fx.b.panels[g.fx.b.active].dir, top,
        "the column on the top level"
    );
    g.repo.write("sub/s.txt", "another\n");
    let ctx = g.fx.drv.ctx.clone();
    g.fx.b
        .git_event(&ctx, GitEvent::WorkTreeChanged { host: None, top });
    g.settle();
    // The editor's own row, the keyboard back in it.
    g.key(Key::F6);
    let said = g.fx.ed_said();
    assert!(
        said.contains("undo history cleared — the file was read again"),
        "{said}"
    );
    assert_eq!(
        g.fx.ed_bytes(),
        b"another\n",
        "read again with no listing of sub"
    );
}

/// §6.4: F9, then a key other than 1, 2 or 3 — that key and its text go; F9, then Esc closes
/// the arming only.
#[test]
fn el3_f9_then_another_key_is_dropped() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.key(Key::F9);
    fx.drv.press_typed(&mut fx.b, Key::X, "x");
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(fx.ed_bytes(), b"plain notes\n", "x went");
    assert!(fx.b.editing.is_some());
    fx.key(Key::F9);
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_some(), "Esc closed the arming only");
    fx.typed("y");
    assert_eq!(fx.ed_bytes(), b"yplain notes\n", "typing again");
}

/// EK-4 (E8) with a viewer over the editor: Ctrl/⌘+Q closes a read-only viewer first, and the
/// editor's close prompt is on screen — not under it.
#[test]
fn ek4_ctrl_q_with_a_viewer_over_the_editor() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("x");
    let copy = fx.cache.join("rev-notes.txt");
    std::fs::create_dir_all(&fx.cache).unwrap();
    std::fs::write(&copy, "an older version\n").unwrap();
    let ctx = fx.drv.ctx.clone();
    let read_only = ReadOnly {
        title: "notes.txt @ abc12345".into(),
        edit: format!("{}/notes.txt", fx.root),
    };
    let copy = copy.to_str().unwrap().to_string();
    fx.b.start_open_with(
        &ctx,
        copy,
        "notes.txt".into(),
        local_connect(),
        None,
        Some(read_only),
    );
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    assert!(
        !crate::gui::Window::close_requested(&mut fx.b),
        "asked first"
    );
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.viewer.is_none(), "the viewer closed first");
    assert!(fx.ed().view.asking(), "the close prompt");
}

/// §9.5 when the window goes: dropping the browser closes the editor's session — a document
/// back at its saved state leaves no journal.
#[test]
fn es3_dropping_the_browser_closes_the_session() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("x");
    fx.ed_wait(|b| {
        let e = b.editing.as_ref().unwrap();
        !e.keeping
            && e.session
                .as_ref()
                .is_some_and(|s| s.journal_dir().is_some())
    });
    let dir = (fx.ed().session.as_ref())
        .and_then(|s| s.journal_dir())
        .map(Path::to_path_buf)
        .unwrap();
    assert!(dir.exists());
    fx.ed_pass(vec![press(Key::Z, command(false))]);
    assert!(fx.ed().view.editor().buffer().is_saved(), "undone");
    let Fx { b, _tmp, .. } = fx;
    drop(b);
    assert!(!dir.exists(), "{dir:?}: no journal of a saved document");
}

/// EW-1 (10 §7.4): the pass the editor's backend changes in gives it no key — they were read
/// for the other backend.
#[test]
fn ew1_the_pass_the_backend_changes_in_gives_no_key() {
    let mut fx = fixture();
    let path = format!("{}/notes.txt", fx.root);
    let before = std::fs::read(&path).unwrap();
    fx.ed_open("notes.txt");
    fx.typed("x");
    crate::gui::mark_terminal(&fx.drv.ctx);
    fx.ed_pass(vec![press(Key::F2, Modifiers::NONE)]);
    fx.ed_quiet();
    assert_eq!(fx.ed().backend, Backend::Terminal);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "F2 of that pass dropped"
    );
}

/// EL-3 (12 §6.3): the column's tab names are its tabs' buttons.
#[test]
fn el3_the_tab_names_are_clickable() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    let grid = Grid::over(fx.drv.ctx.content_rect());
    let cell = |x: u16| grid.rect(cells::Cells::new(x, 1, 1, 1)).center();
    // `[Dir]─Git─`: Git at cells 7–9.
    fx.drv.click(&mut fx.b, cell(8));
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(fx.ed().layout.tab, view::Tab::Git);
    // `─Dir─[Git]`: Dir at cells 2–4.
    fx.drv.click(&mut fx.b, cell(3));
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(fx.ed().layout.tab, view::Tab::Dir);
}

/// EL-3 (12 §6.3): F4 in the Dir tab on the edited file itself — the keyboard back to the
/// editor, no prompt, the edit kept.
#[test]
fn el3_f4_on_the_edited_file_goes_back_to_it() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("x");
    fx.key(Key::F6);
    assert_eq!(
        fx.b.panels[fx.b.active].current().map(|e| e.name.as_str()),
        Some("notes.txt")
    );
    fx.key(Key::F4);
    fx.drv.idle(&mut fx.b, 2);
    assert!(!fx.ed().view.asking(), "no prompt");
    assert_eq!(fx.ed().focus, Focus::Text);
    assert_eq!(fx.ed_bytes(), b"xplain notes\n");
}

/// ES-4's delete guard (12 §9.3): a folder holding the edited file is refused as the file is —
/// Shift+Del then Enter deletes nothing.
#[test]
fn es4_the_delete_guard_covers_a_folder_holding_the_edited_file() {
    let mut fx = fixture();
    fx.ed_bar_on("alpha");
    fx.key(Key::Enter);
    fx.settle();
    fx.ed_open("inner.txt");
    fx.key(Key::F6);
    fx.key(Key::Backspace);
    fx.settle();
    let at = (fx.b.panels[fx.b.active].entries.iter())
        .position(|e| e.name == "alpha")
        .unwrap();
    fx.b.panels[fx.b.active].highlight = at;
    fx.drv.key(&mut fx.b, Key::Delete, Modifiers::SHIFT);
    fx.drv.idle(&mut fx.b, 2);
    fx.key(Key::Enter);
    fx.settle();
    assert!(
        Path::new(&format!("{}/alpha/inner.txt", fx.root)).exists(),
        "Enter cancels on a folder holding the edited file"
    );
}

/// EW-2's state (10 §7.4, v4) carries `(guessed)`: the editor given its own part again still
/// asks at the first Hangul.
#[test]
fn ew2_v4_carries_guessed() {
    let mut fx = fixture();
    let utf16: Vec<u8> = "hello world\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(format!("{}/wide.txt", fx.root), utf16).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.ed_open("wide.txt");
    let part = fx.b.editor_part().unwrap();
    fx.ed_drop();
    let ctx = fx.drv.ctx.clone();
    fx.b.give_editor(&ctx, part);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    fx.typed("한");
    assert!(fx.ed().view.asking(), "still guessed: the question");
}

// ---------------------------------------------------------------------------------------------
// Fix-check: the keyboard back through a viewer, the read's ends, the tree.

/// `notes.txt` 1 MiB long, listed again.
fn ed_big_notes(fx: &mut Fx) {
    let line = "a line of notes\n";
    let path = format!("{}/notes.txt", fx.root);
    std::fs::write(path, line.repeat((1 << 20) / line.len())).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
}

/// EL-6 through a viewer the git panel opened (E40, 12 §6.2): `git_wide` on, Shift+F3 on a
/// commit's file (a revision's viewer) or on the uncommitted row's (the working file's, which F4
/// closes until the editor opens), F4 there, Esc back to a viewer, Esc out of it — the git panel
/// has the keyboard again, wide as before.
#[test]
fn el6_through_a_revisions_viewer_the_git_panel_has_the_keyboard_back() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    for row in ["third", "Uncommitted changes (2)"] {
        let mut g = super::s2::Gx::new(super::s2::small(&git));
        g.wait_for_the_panel();
        g.tab_into_git();
        g.with(Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
        g.settle();
        assert!(g.fx.b.git.wide);
        g.bar_to(row);
        g.key(Key::Enter);
        ed_details(&mut g, "a.txt");
        ed_pane_to(&mut g, "a.txt");
        g.with(Key::F3, Modifiers::SHIFT);
        g.until("the viewer", |b| b.viewer.is_some() && b.ready());
        g.settle();
        g.key(Key::F4);
        g.fx.ed_wait(|b| b.editing.is_some() && b.ready());
        g.key(Key::Escape);
        g.fx.ed_wait(|b| b.editing.is_none() && b.viewer.is_some() && b.ready());
        g.key(Key::Escape);
        g.settle();
        assert!(g.fx.b.viewer.is_none(), "{row}");
        assert!(
            g.fx.b.git_focused().is_some(),
            "{row}: the git panel has the keyboard"
        );
        assert!(g.fx.b.git.wide, "{row}: wide as before");
    }
}

/// §9.4 and the editor's own Save (E30): a remote look asked before a Save that lands after it
/// says nothing — the baseline it compared with has moved, so it looks again.
#[test]
fn es4_a_look_asked_before_a_save_says_nothing_after_it() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    fx.ed_open("notes.txt");
    fx.typed("x");
    let ctx = fx.drv.ctx.clone();
    let dirs = vec![fx.root.clone()];
    let host = Some("box".to_string());
    fx.b.event(&ctx, BrowserEvent::FilesChanged { host, dirs });
    // The stat is taken before the Save and lands after it.
    std::thread::sleep(Duration::from_millis(300));
    fx.b.editor_command(&ctx, crate::edit::arm::Command::Save);
    fx.settle();
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.ed().view.editor().buffer().is_saved(), "saved");
    let said = fx.ed_said();
    assert!(!said.contains("changed on disk"), "{said}");
}

/// 12 §7.3: Reload, from the conflict dialog, says the undo history went.
#[test]
fn es2_reload_says_the_undo_history_went() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("x");
    let path = format!("{}/notes.txt", fx.root);
    std::fs::write(&path, "another writer\n").unwrap();
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(fx.ed().view.asking(), "the conflict dialog");
    fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
    fx.ed_quiet();
    if fx.ed().view.asking() {
        // Reload's own question: the edits go.
        fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
        fx.ed_quiet();
    }
    assert_eq!(fx.ed_bytes(), b"another writer\n", "read again");
    let said = fx.ed_said();
    assert!(
        said.contains("undo history cleared — the file was read again"),
        "{said}"
    );
}

/// EW-2 (10 §7.4): a switch from the Git tab carries where the keyboard was before F4, not the
/// column's — a list's F4 is a list's on the other side when the editor there closes.
#[test]
fn ew2_the_state_carries_the_keyboard_before_f4() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    g.fx.ed_open("b.txt");
    g.key(Key::F6);
    g.key(Key::Tab);
    g.until("the Git tab", |b| b.git_focused().is_some());
    let state = g.fx.b.take_state(&g.fx.drv.ctx);
    assert!(!state.git_focus, "the list had the keyboard at F4");
    let e = state.editor.expect("the editor");
    assert_eq!(
        (e.tab, e.focus),
        (view::Tab::Git, switch_state::EditorFocus::Column)
    );
}

/// 12 §6.2: F4 in a revision's viewer on a working file that is refused at once (no regular
/// file) — the viewer stays, the line says why, nothing is kept behind.
#[test]
fn el2_a_refused_working_file_keeps_the_revisions_viewer() {
    let mut fx = fixture();
    let pipe = format!("{}/pipe.txt", fx.root);
    mkfifo(&pipe);
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    let copy = fx.cache.join("rev-pipe.txt");
    std::fs::create_dir_all(&fx.cache).unwrap();
    std::fs::write(&copy, "an older version\n").unwrap();
    let ctx = fx.drv.ctx.clone();
    let read_only = ReadOnly {
        title: "pipe.txt @ abc12345".into(),
        edit: pipe.clone(),
    };
    let copy = copy.to_str().unwrap().to_string();
    let local = local_connect();
    fx.b.start_open_with(&ctx, copy, "pipe.txt".into(), local, None, Some(read_only));
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    fx.key(Key::F4);
    fx.drv.idle(&mut fx.b, 2);
    unblock(&pipe);
    assert!(fx.b.ed.reading.is_none() && fx.b.editing.is_none());
    assert!(
        fx.b.viewer.as_ref().is_some_and(|v| v.views.read_only()),
        "the viewer stays"
    );
    assert!(fx.b.ed.behind.is_none(), "nothing behind");
    let said = fx.b.status_line().text;
    assert!(said.contains("not a regular file"), "{said}");
}

/// The switch's HOST half (10 §7.4, X2-switch) asks the front: a viewer over a clean editor whose
/// own prompt is up does not stay — the state taken for it is kept.
#[test]
fn ew2_a_viewer_over_the_editor_is_the_one_asked_whether_it_stays() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    let ctx = fx.drv.ctx.clone();
    let other = format!("{}/zeta.md", fx.root);
    fx.b.start_open(&ctx, other, "zeta.md".into());
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    fx.key(Key::Enter);
    fx.drv.press_typed(&mut fx.b, Key::Num4, "4");
    fx.drv.press_typed(&mut fx.b, Key::Num1, "1");
    fx.drv.idle(&mut fx.b, 2);
    // Esc leaves the hex field, Esc again the viewer: its prompt.
    let question = |b: &mut Browser| {
        (b.viewer.as_mut())
            .is_some_and(|v| v.embedded.window.view_state() == crate::view_keys::State::Question)
    };
    for _ in 0..2 {
        if !question(&mut fx.b) {
            fx.key(Key::Escape);
            fx.drv.idle(&mut fx.b, 2);
        }
    }
    assert!(question(&mut fx.b), "the viewer's prompt is up");
    assert!(
        !fx.b.viewer_stays(),
        "the viewer's prompt answers, not the editor"
    );
}

/// §9.4 (E30): a clean local editor whose re-read fails says so, and the same change does not
/// make it read again at the next event.
#[test]
fn es4_a_failed_re_read_says_so_once() {
    use std::os::unix::fs::PermissionsExt as _;
    // Wide enough for the whole line on the status row.
    let mut fx = fixture_at((1600.0, 640.0));
    fx.ed_open("notes.txt");
    let path = format!("{}/notes.txt", fx.root);
    std::fs::write(&path, "changed outside\n").unwrap();
    let mode = |m: u32| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m));
    mode(0o000).unwrap();
    let ctx = fx.drv.ctx.clone();
    let changed = |fx: &mut Fx| {
        let dirs = vec![fx.root.clone()];
        fx.b.event(&ctx, BrowserEvent::FilesChanged { host: None, dirs });
        fx.settle();
    };
    changed(&mut fx);
    let said = fx.ed_said();
    mode(0o644).unwrap();
    assert!(
        said.contains("notes.txt changed on disk; reading it again failed:")
            && said.contains("— Save will ask"),
        "{said}"
    );
    assert_eq!(fx.ed_bytes(), b"plain notes\n");
    // Readable again, the same change: not read again (Ctrl+R does it).
    changed(&mut fx);
    assert_eq!(fx.ed_bytes(), b"plain notes\n", "not read again");
}

/// 12 §7.4, the read's ends: a read on its way stops when the window goes — dropped, or closed
/// through `close_requested` — and when another read replaces it: within 1 s, where its slow
/// part would take 3 (12 replies of 64 KiB past the first 256 KiB, 250 ms each).
#[test]
fn el2_a_read_in_flight_stops_with_the_window_or_another_read() {
    for way in 0..3 {
        let (connect, read) = odd_fs("notes.txt", Odd::Slow);
        let mut fx = fixture_with(Some("box"), connect, None);
        ed_big_notes(&mut fx);
        // Past the preview's first screen its stream is slow, so the read F4 makes on it (12
        // E15) never finds the file cached whole.
        read.from.store(256 << 10, Ordering::Relaxed);
        read.delay.store(250, Ordering::Relaxed);
        read.armed.store(true, Ordering::Relaxed);
        fx.ed_bar_on("notes.txt");
        let before = read.taken.load(Ordering::Relaxed);
        fx.key(Key::F4);
        // A slow reply after F4: the read is inside the slow part, 250 ms a reply.
        ed_taken_past(&mut fx, &read, before);
        assert!(fx.b.ed.reading.is_some(), "{way}: on its way");
        let done = ed_reading_done(&fx);
        let ctx = fx.drv.ctx.clone();
        let abs = format!("{}/notes.txt", fx.root);
        let kept = match way {
            0 => {
                let Fx { b, _tmp, .. } = fx;
                drop(b);
                Some(_tmp)
            }
            1 => {
                assert!(crate::gui::Window::close_requested(&mut fx.b), "{way}");
                None
            }
            _ => {
                // A second read: the first is cancelled (each counts as one call).
                fx.b.start_editor(&ctx, abs, "notes.txt".into(), editing::From::List, None);
                None
            }
        };
        assert!(ed_done(&done, 1), "{way}: the read stopped");
        drop(kept);
    }
}

/// The browser on `repo` posing as host `box` (its files read over `connect`), with its git panel.
fn remote_gx(repo: crate::git::history::fixture::Repo, connect: Connect) -> super::s2::Gx {
    let tmp = tempfile::tempdir().unwrap();
    let root = repo.top().to_string();
    let cache = tmp.path().join("cache");
    let local = repo.local();
    let git: GitConnect = Arc::new(move || Ok(GitRunner::local(local.clone())));
    let b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect,
        label: Some("box".into()),
        destination: None,
        abs: root.clone(),
        cache: cache.clone(),
        state_dir: tmp.path().join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: Some(git),
    });
    let mut fx = Fx {
        _tmp: tmp,
        root,
        cache,
        drv: Driver::new(1000.0, 700.0),
        b,
        launched: Arc::default(),
    };
    fx.settle();
    super::s2::Gx { repo, fx }
}

/// 12 §7.4: while the editor's read is on its way the git panel's keys wait as the list's do —
/// a second F4 there starts no second read, ↓ moves nothing.
#[test]
fn el2_the_git_panels_keys_wait_for_the_read() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let repo = super::s2::small(&git);
    let line = "a line of a\n";
    repo.write("a.txt", line.repeat((1 << 20) / line.len()));
    let (connect, read) = odd_fs("a.txt", Odd::Slow);
    let mut g = remote_gx(repo, connect);
    g.wait_for_the_panel();
    g.tab_into_git();
    g.bar_to("Uncommitted changes (2)");
    g.key(Key::Enter);
    ed_details(&mut g, "a.txt");
    ed_pane_to(&mut g, "a.txt");
    read.armed.store(true, Ordering::Relaxed);
    g.key(Key::F4);
    g.idle(2);
    let first = (g.fx.b.ed.reading.as_ref()).map(|r| r.cancel.clone());
    let first = first.expect("on its way");
    g.key(Key::F4);
    g.key(Key::ArrowDown);
    g.idle(2);
    let now = (g.fx.b.ed.reading.as_ref()).map(|r| r.cancel.clone());
    let same = now.is_some_and(|now| Arc::ptr_eq(&now, &first));
    assert!(
        same && !first.load(Ordering::Relaxed),
        "one read, still on its way"
    );
    let on = g.panel().view.pane_file().map(|f| f.path.clone());
    assert_eq!(on.as_deref(), Some("a.txt"), "the pane's bar stayed");
    g.key(Key::Escape);
    g.idle(2);
    assert!(g.fx.b.ed.reading.is_none());
}

/// 02 §3.1 rule 1a: the tree under the editor is kept and back when it closes — F4 in a viewer
/// opened over the tree (a reveal that landed late), Esc back to that viewer: the tree is there,
/// and shows once the viewer closes.
#[test]
fn el1_the_tree_comes_back_after_the_editor() {
    let mut fx = fixture();
    let root = fx.root.clone();
    let _tree = super::s5::with_tree(&mut fx, &root);
    super::s5::open_tree(&mut fx, Modifiers::NONE);
    let ctx = fx.drv.ctx.clone();
    fx.b.start_open(&ctx, format!("{root}/notes.txt"), "notes.txt".into());
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(fx.b.tree.is_none(), "not under the editor's keys");
    fx.key(Key::Escape);
    fx.ed_wait(|b| b.editing.is_none() && b.viewer.is_some() && b.ready());
    assert!(fx.b.tree.is_some(), "the tree back under the viewer");
    let ctx = fx.drv.ctx.clone();
    fx.b.leave(&ctx, Exit::List);
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(fx.b.shown.clone().unwrap()[0], view::Content::Tree);
}

/// 12 §7.4: a remote file that shrinks while it is read, with no preview (dual mode), is
/// refused: the stream finds it shorter than the stat it opened at.
#[test]
fn el2_a_remote_file_that_shrinks_is_refused() {
    let (connect, read) = odd_fs("notes.txt", Odd::Shrinks);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.settle();
    fx.key(Key::F9);
    fx.ed_bar_on("notes.txt");
    read.armed.store(true, Ordering::Relaxed);
    fx.key(Key::F4);
    fx.ed_wait(|b| b.ed.reading.is_none());
    assert!(fx.b.editing.is_none());
    let said = fx.b.status_line().text;
    assert!(said.contains("changed while it was read"), "{said}");
}

/// 12 §7.4: an empty file opens empty, here and on a remote.
#[test]
fn el2_a_zero_byte_file_opens_empty() {
    for label in [None, Some("box")] {
        let mut fx = fixture_with(label, local_connect(), None);
        std::fs::write(format!("{}/empty.txt", fx.root), "").unwrap();
        let root = fx.root.clone();
        fx.b.list(None, root, None, None);
        fx.settle();
        fx.ed_open("empty.txt");
        assert_eq!(fx.ed_bytes(), b"", "{label:?}");
        fx.typed("x");
        fx.key(Key::F2);
        fx.ed_quiet();
        let path = format!("{}/empty.txt", fx.root);
        assert_eq!(std::fs::read(&path).unwrap(), b"x", "{label:?}: saved");
    }
}

// ---------------------------------------------------------------------------------------------
// ED-stream (12 §7.4, E14, E15, ES-6): the remote read on the opening's stream.

/// The browser in preview mode "on host box" over real SFTP (this machine's `sftp-server`),
/// every connection metered with these budgets ([`Meter`]), `name` holding `body` — or, as
/// `Err(size)`, `size` bytes, sparse — and listed. `None` (the test skips) where there is no
/// `sftp-server`.
fn sftp_box(
    name: &str,
    body: Result<&[u8], u64>,
    (stream_budget, whole_budget): (u64, u64),
) -> Option<(Fx, Arc<Meter>)> {
    crate::remote::SftpRemote::local_server()?;
    let meter = Meter::new(stream_budget, whole_budget);
    let connect = meter.connect(|| {
        let server = crate::remote::SftpRemote::local_server().expect("sftp-server");
        Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
    });
    let mut fx = fixture_with(Some("box"), connect, None);
    let abs = format!("{}/{name}", fx.root);
    match body {
        Ok(bytes) => std::fs::write(&abs, bytes).unwrap(),
        Err(size) => std::fs::File::create(&abs).unwrap().set_len(size).unwrap(),
    }
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    Some((fx, meter))
}

/// What has crossed the metered connections: the streams' bytes and the whole reads'.
fn crossed(meter: &Meter) -> u64 {
    meter.stream_bytes.load(Ordering::SeqCst) + meter.whole_bytes.load(Ordering::SeqCst)
}

/// Passes until nothing more crosses for 200 ms (at most 20 s): what the preview read is all
/// in. What crossed then.
fn crossing_ends(fx: &mut Fx, meter: &Meter) -> u64 {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut seen = crossed(meter);
    loop {
        for _ in 0..4 {
            fx.drv.idle(&mut fx.b, 1);
            std::thread::sleep(Duration::from_millis(50));
        }
        let now = crossed(meter);
        if now == seen || std::time::Instant::now() > deadline {
            return now;
        }
        seen = now;
    }
}

/// ES-6 (12 §7.4, E14, E15), over real SFTP: a remote 6 MiB text, previewed, then F4 — the
/// editor's whole read is a `Bulk` reader on the preview's stream, so what crossed grows by the
/// file's size less what the preview had read, within one 64 KiB block; nothing is read whole
/// and no session is opened for it. A Save connects the editor's `Origin` (its first use), and
/// the sessions never pass 2 — through the Save and the editor's close, the preview made again
/// on the window's preview session.
#[test]
fn es6_a_previewed_remote_text_reads_only_what_the_preview_did_not() {
    const SIZE: usize = 6 << 20;
    let block = crate::stream::BLOCK;
    let body = lines_of(SIZE);
    // Streams: the file once, then the preview made again over the saved file (its 4 MiB
    // index, 02 §4.3). Whole reads: none for the editor's read; a Save's re-read and link
    // check read it twice.
    let budgets = (SIZE as u64 + (4 << 20) + 4 * block, 3 * SIZE as u64);
    let Some((mut fx, meter)) = sftp_box("big.txt", Ok(&body), budgets) else {
        return;
    };
    fx.ed_bar_on("big.txt");
    let previewed = crossing_ends(&mut fx, &meter);
    assert!(
        previewed > 0 && previewed < SIZE as u64 - block,
        "{previewed}: the preview read a part of it"
    );
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        1,
        "the preview session"
    );
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(fx.b.editing.is_some(), "{}", fx.b.status_line().text);
    assert!(fx.ed_bytes() == body, "the file, whole");
    let grew = crossed(&meter) - previewed;
    let rest = SIZE as u64 - previewed;
    assert!(
        grew.abs_diff(rest) <= block,
        "grew by {grew}: the file less what the preview read is {rest}"
    );
    let asked: u64 = (meter.asked.lock().unwrap().iter())
        .map(|a| u64::from(a.2))
        .sum();
    assert!(
        asked <= SIZE as u64 + block,
        "{asked} bytes asked: none twice"
    );
    assert_eq!(
        meter.whole_bytes.load(Ordering::SeqCst),
        0,
        "nothing read whole"
    );
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        1,
        "no session opened for the read"
    );
    fx.typed("x");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed().view.editor().buffer().is_saved(),
        "{}",
        fx.ed_said()
    );
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        2,
        "the Origin, at the first Save (E14)"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, REST);
    fx.settle();
    assert!(fx.b.editing.is_none());
    crossing_ends(&mut fx, &meter);
    assert!(
        fx.b.preview.shown_window().is_some(),
        "the preview made again"
    );
    // The `Origin`'s session went with the editor: the preview's alone is left.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while meter.live.load(Ordering::SeqCst) != 1 && std::time::Instant::now() < deadline {
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        meter.live.load(Ordering::SeqCst),
        1,
        "the Origin closed with the editor"
    );
    let peak = meter.peak.load(Ordering::SeqCst);
    assert!(peak <= 2, "{peak} sessions at once");
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        2,
        "on the window's session"
    );
    assert!(!meter.tripped(), "within the budgets");
}

/// ES-6's second half: a 300 MiB remote text — F4 refused with the line, and nothing of it read
/// for the editor: from the list (its listed size), and for a file no listing has (the stat's
/// size, as a v4 switch's `edit=` meets it), before the sniff and before any stream opens.
#[test]
fn es6_a_300_mib_remote_text_is_refused_with_nothing_read() {
    const SIZE: u64 = 300 << 20;
    let Some((mut fx, meter)) = sftp_box("huge.log", Err(SIZE), (64 << 20, 0)) else {
        return;
    };
    fx.ed_bar_on("huge.log");
    let before = crossing_ends(&mut fx, &meter);
    let streams = meter.opened.lock().unwrap().len();
    let (heads, connects) = (
        meter.heads.load(Ordering::SeqCst),
        meter.connects.load(Ordering::SeqCst),
    );
    fx.key(Key::F4);
    fx.drv.idle(&mut fx.b, 4);
    assert!(fx.b.ed.reading.is_none() && fx.b.editing.is_none());
    let said = fx.b.status_line().text;
    assert!(
        said.contains("huge.log is 314.6 MB: the editor reads files of at most 256 MiB"),
        "{said}"
    );
    assert_eq!(crossing_ends(&mut fx, &meter), before, "nothing read");
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        connects,
        "no session"
    );
    // Not listed: the worker's stat refuses it.
    let abs = format!("{}/unlisted.log", fx.root);
    std::fs::File::create(&abs).unwrap().set_len(SIZE).unwrap();
    let ctx = fx.drv.ctx.clone();
    let name = "unlisted.log".to_string();
    assert!(fx
        .b
        .start_editor(&ctx, abs, name, editing::From::List, None));
    fx.ed_wait(|b| b.ed.reading.is_none());
    assert!(fx.b.editing.is_none());
    let said = fx.b.status_line().text;
    assert!(
        said.contains("unlisted.log is 314.6 MB: the editor reads files of at most 256 MiB"),
        "{said}"
    );
    assert_eq!(crossing_ends(&mut fx, &meter), before, "nothing read");
    assert_eq!(meter.heads.load(Ordering::SeqCst), heads, "no sniff");
    assert_eq!(meter.opened.lock().unwrap().len(), streams, "no stream");
    assert!(!meter.tripped());
}

/// A text of `size` bytes in lines, in `name` under the fixture's folder, listed.
fn ed_text_file(fx: &mut Fx, name: &str, size: usize) -> Vec<u8> {
    let body = lines_of(size);
    std::fs::write(format!("{}/{name}", fx.root), &body).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    body
}

/// ES-6, Esc (12 §7.4): a previewed remote text whose rest comes slowly — F4, Esc while the read
/// is on its way on the preview's stream: nothing opens, at once; the read stops within 2 s, where
/// its slow part would take 4 (16 replies of 64 KiB past 5 MiB, 250 ms each); the preview is the
/// one that was there, the same window.
#[test]
fn es6_esc_cancels_a_read_on_the_previews_stream() {
    let (connect, odd) = odd_fs("big.txt", Odd::Slow);
    let mut fx = fixture_with(Some("box"), connect, None);
    ed_text_file(&mut fx, "big.txt", 6 << 20);
    // Past what the preview reads (its index stops at 4 MiB, 02 §4.3) the stream is slow.
    odd.from.store(5 << 20, Ordering::Relaxed);
    odd.delay.store(250, Ordering::Relaxed);
    odd.armed.store(true, Ordering::Relaxed);
    fx.ed_bar_on("big.txt");
    let window = fx.b.preview.shown_window();
    assert!(window.is_some(), "the preview");
    assert_eq!(
        odd.taken.load(Ordering::Relaxed),
        0,
        "the preview reads none of it"
    );
    fx.key(Key::F4);
    // The read is past what the preview cached, on the slow part, before Esc.
    ed_taken_past(&mut fx, &odd, 0);
    assert!(fx.b.ed.reading.is_some(), "on its way");
    let done = ed_reading_done(&fx);
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.ed.reading.is_none(), "Esc: nothing opens, at once");
    assert!(fx.b.editing.is_none());
    let said = fx.b.status_line().text;
    assert!(said.contains("cancelled; big.txt was not opened"), "{said}");
    assert!(ed_done(&done, 2), "the read stopped");
    fx.settle();
    assert_eq!(fx.b.preview.shown_window(), window, "the preview as it was");
}

/// ES-6, a read that fails (12 §6.2's last column): a previewed remote text whose rest cannot be
/// read — F4: nothing opens, the status row says why, and the preview is the one that was there,
/// the same window.
#[test]
fn es6_a_failed_read_gives_the_preview_back() {
    let (connect, odd) = odd_fs("big.txt", Odd::Fails);
    let mut fx = fixture_with(Some("box"), connect, None);
    ed_text_file(&mut fx, "big.txt", 6 << 20);
    odd.from.store(5 << 20, Ordering::Relaxed);
    odd.armed.store(true, Ordering::Relaxed);
    fx.ed_bar_on("big.txt");
    let window = fx.b.preview.shown_window();
    assert!(window.is_some(), "the preview");
    fx.key(Key::F4);
    fx.ed_wait(|b| b.ed.reading.is_none());
    assert!(fx.b.editing.is_none(), "nothing opens");
    let said = fx.b.status_line();
    assert!(said.error, "{}", said.text);
    assert!(
        said.text.contains("the connection dropped"),
        "{}",
        said.text
    );
    assert_eq!(fx.b.preview.shown_window(), window, "the preview as it was");
}

/// 12 §7.4: the read takes the preview's cached blocks as the version its stream opened. A
/// change the stream cannot see — the same size, the same second — is not in the editor, and
/// Save does not write over it: the conflict dialog (E22), the file as the other writer left it.
#[test]
fn es6_a_change_the_stream_has_not_seen_is_caught_at_save() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    let path = format!("{}/notes.txt", fx.root);
    fx.ed_bar_on("notes.txt");
    let then = mtime(&path);
    std::fs::write(&path, "PLAIN NOTES\n").unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(then).unwrap();
    drop(file);
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert_eq!(fx.ed_bytes(), b"plain notes\n", "the stream's version");
    fx.typed("x");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed().view.asking(),
        "the conflict dialog: {}",
        fx.ed_said()
    );
    let grid = Grid::over(fx.drv.ctx.content_rect());
    let screen = fx.ed_rows(grid.cols, grid.rows).join("\n");
    assert!(screen.contains("its content changed"), "{screen}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "PLAIN NOTES\n");
}

/// 12 E14 from the Enter viewer: F4 reads the file on the stream the viewer's views share (the
/// preview's, handed over) — the blocks it holds are not read again, no session is opened for
/// the read, and none for a preview while it is on its way (the viewer it left is not prepared
/// again behind it).
#[test]
fn es6_f4_in_the_viewer_reads_on_its_stream() {
    const SIZE: usize = 2 << 20;
    let block = crate::stream::BLOCK;
    let body = lines_of(SIZE);
    let budgets = (SIZE as u64 + 2 * block, 0);
    let Some((mut fx, meter)) = sftp_box("big.txt", Ok(&body), budgets) else {
        return;
    };
    fx.ed_bar_on("big.txt");
    fx.open("big.txt");
    let viewed = crossing_ends(&mut fx, &meter);
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(fx.b.editing.is_some(), "{}", fx.b.status_line().text);
    assert!(fx.ed_bytes() == body, "the file, whole");
    let grew = crossed(&meter) - viewed;
    let rest = SIZE as u64 - viewed;
    assert!(
        grew.abs_diff(rest) <= block,
        "grew by {grew}, the rest is {rest}"
    );
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        1,
        "no session opened"
    );
    assert_eq!(
        meter.peak.load(Ordering::SeqCst),
        1,
        "one session throughout"
    );
    assert!(!meter.tripped());
}

/// 12 E14 with nothing to lend (dual mode, no preview), over real SFTP: F4 opens a stream for the
/// read as an opening opens one — the file whole, nothing read whole, nothing asked twice, that
/// stream closed with the read — and the `Origin` connects at the first Save, the sessions never
/// more than 2.
#[test]
fn es6_with_no_preview_the_read_opens_a_stream_of_its_own() {
    const SIZE: usize = 2 << 20;
    let block = crate::stream::BLOCK;
    let body = lines_of(SIZE);
    let budgets = (SIZE as u64 + block, 3 * SIZE as u64);
    let Some((mut fx, meter)) = sftp_box("big.txt", Ok(&body), budgets) else {
        return;
    };
    fx.key(Key::F9);
    fx.ed_bar_on("big.txt");
    assert_eq!(meter.connects.load(Ordering::SeqCst), 0, "no preview");
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(fx.b.editing.is_some(), "{}", fx.b.status_line().text);
    assert!(fx.ed_bytes() == body, "the file, whole");
    assert_eq!(
        meter.whole_bytes.load(Ordering::SeqCst),
        0,
        "nothing read whole"
    );
    assert_eq!(meter.opened.lock().unwrap().len(), 1, "one stream");
    assert_eq!(meter.connects.load(Ordering::SeqCst), 1, "its connection");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while meter.closed.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        meter.closed.lock().unwrap().len(),
        1,
        "closed with the read"
    );
    fx.typed("x");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed().view.editor().buffer().is_saved(),
        "{}",
        fx.ed_said()
    );
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        2,
        "the Origin, at the first Save (E14)"
    );
    let peak = meter.peak.load(Ordering::SeqCst);
    assert!(peak <= 2, "{peak} sessions at once");
    assert!(!meter.tripped(), "nothing asked twice");
}

/// 12 §9.2's Reload on a remote file, over real SFTP: the conflict dialog's Reload reads the file
/// again whole over the editor's `Origin` (`read_remote`) — the other writer's bytes and the undo
/// line — with no session more than the Save's.
#[test]
fn es6_reload_reads_a_remote_file_again_over_the_origin() {
    let budgets = (1 << 20, 1 << 20);
    let Some((mut fx, meter)) = sftp_box("notes.txt", Ok(b"plain notes\n"), budgets) else {
        return;
    };
    fx.ed_open("notes.txt");
    fx.typed("x");
    let path = format!("{}/notes.txt", fx.root);
    std::fs::write(&path, "another writer\n").unwrap();
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed().view.asking(),
        "the conflict dialog: {}",
        fx.ed_said()
    );
    let connects = meter.connects.load(Ordering::SeqCst);
    let reads = meter.whole_reads.load(Ordering::SeqCst);
    fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
    fx.ed_quiet();
    if fx.ed().view.asking() {
        // Reload's own question: the edits go.
        fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
        fx.ed_quiet();
    }
    assert_eq!(fx.ed_bytes(), b"another writer\n", "read again");
    let said = fx.ed_said();
    assert!(
        said.contains("undo history cleared — the file was read again"),
        "{said}"
    );
    assert!(
        meter.whole_reads.load(Ordering::SeqCst) > reads,
        "read whole over the Origin"
    );
    assert_eq!(
        meter.connects.load(Ordering::SeqCst),
        connects,
        "on the Save's session"
    );
    let peak = meter.peak.load(Ordering::SeqCst);
    assert!(peak <= 2, "{peak} sessions at once");
}

/// 12 §15's `open=A;edit=B` on a remote folder: `edit=` plays at the next listing, A's viewer up —
/// the editor titled B reads B, never A's stream (12 E14 lends a viewer's stream only to a read of
/// its own file).
#[test]
fn es6_open_a_then_edit_b_reads_b() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    // A in UTF-16LE (its BOM), B in UTF-8: the editor takes B's encoding, not A's viewer's.
    let mut wide = vec![0xFF, 0xFE];
    wide.extend("wide notes\n".encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(format!("{}/wide.txt", fx.root), wide).unwrap();
    let state = crate::gui::State::parse("open=wide.txt;edit=zeta.md").unwrap();
    fx.b.scripted(&state);
    let root = fx.root.clone();
    fx.b.list(None, root.clone(), None, None);
    fx.ed_wait(|b| b.viewer.is_some() && b.ready());
    let viewed = fx.b.viewer.as_ref().map(|v| v.abs.clone());
    assert!(
        viewed.is_some_and(|v| v.ends_with("/wide.txt")),
        "A's viewer"
    );
    let shown = (fx.b.viewer.as_ref()).and_then(|v| v.embedded.window.encoding());
    assert_eq!(
        shown.map(|(e, _)| e.label()),
        Some("UTF-16LE"),
        "A's encoding"
    );
    fx.b.list(None, root, None, None);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(fx.b.editing.is_some(), "{}", fx.b.status_line().text);
    assert_eq!(fx.ed().name, "zeta.md");
    assert_eq!(fx.ed_bytes(), b"# zeta\n", "B's bytes");
    let target = (fx.ed().session.as_ref()).map(|s| s.target().to_string());
    assert!(target.is_some_and(|t| t.ends_with("/zeta.md")), "B's Saves");
    let encoding = fx.ed().view.editor().buffer().encoding();
    assert_eq!(encoding.label(), "UTF-8", "B's encoding");
}

/// 12 §7.4 through a link retargeted after its preview: `conf.txt` → `a.txt` previewed, then
/// pointed at `b.txt`. The preview's stream reads `a.txt`, so it is not lent: F4 reads `b.txt`, the
/// file the link names now, and Saves go there.
#[test]
fn es6_a_link_retargeted_after_its_preview_reads_what_it_names_now() {
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    let (a, b, link) = (
        format!("{}/a.txt", fx.root),
        format!("{}/b.txt", fx.root),
        format!("{}/conf.txt", fx.root),
    );
    std::fs::write(&a, "version a\n").unwrap();
    std::fs::write(&b, "version b\n").unwrap();
    std::os::unix::fs::symlink("a.txt", &link).unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.ed_bar_on("conf.txt");
    let lent = fx.b.preview.stream(&link).map(|s| s.abs);
    assert!(
        lent.is_some_and(|s| s.ends_with("/a.txt")),
        "the preview reads a"
    );
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("b.txt", &link).unwrap();
    fx.key(Key::F4);
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert!(fx.b.editing.is_some(), "{}", fx.b.status_line().text);
    assert_eq!(fx.ed_bytes(), b"version b\n", "what the link names now");
    let target = (fx.ed().session.as_ref()).map(|s| s.target().to_string());
    assert!(
        target.is_some_and(|t| t.ends_with("/b.txt")),
        "its Saves go to b"
    );
    fx.typed("x");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert_eq!(
        std::fs::read_to_string(&b).unwrap(),
        "xversion b\n",
        "saved to b"
    );
    assert_eq!(
        std::fs::read_to_string(&a).unwrap(),
        "version a\n",
        "a untouched"
    );
}

// ---------------------------------------------------------------------------------------------
// ED-progress (12 §9.1's "While it runs", §9.4, §9.5): the editor's Save, its reads again and
// Restore on a worker — the window never waits on the network, and Esc stops what can be.

impl Fx {
    /// Passes until the editor's job, and what it set off, has ended: the browser ready again.
    fn ed_quiet(&mut self) {
        self.settle();
        self.drv.idle(&mut self.b, 2);
    }
}

/// The browser posing as host `box` over [`Odd::Held`] connections, 200 cells wide (the
/// status row's whole line), the editor open on `notes.txt`; the hold armed, not on.
fn ep_held_editor() -> (Fx, Arc<OddRead>, String) {
    let (connect, odd) = odd_fs("notes.txt", Odd::Held);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.drv.resize(1600.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.settle();
    fx.ed_open("notes.txt");
    odd.armed.store(true, Ordering::Relaxed);
    let path = format!("{}/notes.txt", fx.root);
    (fx, odd, path)
}

/// Passes until `done` (at most 10 s, sleeping between them, as the worker runs on its own):
/// whether it came.
pub(super) fn ep_until(fx: &mut Fx, mut done: impl FnMut(&Fx) -> bool) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !done(fx) && std::time::Instant::now() < deadline {
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(Duration::from_millis(5));
    }
    done(fx)
}

/// The staged copies a Save or Save copy left in the cache (`.edits/…/<stem>.edited-…`): named
/// nowhere, so none may be left behind a stop.
fn ep_staged(fx: &Fx) -> Vec<PathBuf> {
    files(&fx.cache.join(".edits"))
        .into_iter()
        .filter(|f| f.to_string_lossy().contains(".edited-"))
        .collect()
}

/// Until the editor's journal says kept: the edits so far are its last generation.
fn ep_kept(fx: &mut Fx) -> PathBuf {
    let t0 = std::time::Instant::now();
    loop {
        let e = fx.b.editing.as_mut().expect("the editor is open");
        let session = e.session.as_mut().expect("a session");
        match session.keep(e.view.editor()) {
            crate::journal::Keep::Kept => {
                return session.journal_dir().expect("a journal").to_path_buf()
            }
            crate::journal::Keep::Keeping if t0.elapsed() < Duration::from_secs(30) => {
                std::thread::sleep(Duration::from_millis(2))
            }
            other => panic!("{other:?}"),
        }
    }
}

/// A journal's files and their bytes, by name.
fn ep_journal(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = (std::fs::read_dir(dir).unwrap().flatten())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(e.path()).unwrap())
        })
        .collect();
    all.sort();
    all
}

/// The tests' hold on the editor's job results, on: each worker waits, its operation done.
fn ep_hold(fx: &mut Fx) -> Arc<editing::Hold> {
    let gate = Arc::new(editing::Hold::default());
    gate.on.store(true, Ordering::SeqCst);
    fx.b.ed.hold_results = Some(gate.clone());
    gate
}

/// What a Save leaves beside the file it writes: its temp, its link (`.notes.txt.sopen-…`).
fn ep_left(fx: &Fx) -> Vec<String> {
    (std::fs::read_dir(&fx.root).unwrap().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".sopen-"))
        .collect()
}

/// ED-progress (12 §9.1's "While it runs"): a remote Save whose upload the server holds — the
/// window's passes go on meanwhile (F2's pass and every one after return with the upload still
/// held, so none waits on the network), the status row says where the Save is and that Esc
/// stops it, and an edit typed meanwhile is refused; let go, the Save lands as it did on the
/// window's thread: the file holds the edit and the editor is clean.
#[test]
fn ep1_a_held_remote_save_keeps_the_passes_going() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    odd.held.store(true, Ordering::Relaxed);
    fx.key(Key::F2);
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "F2's pass waited for the held upload"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the upload reached the hold"
    );
    let before = fx.ed_bytes();
    for _ in 0..20 {
        fx.drv.idle(&mut fx.b, 1);
    }
    fx.typed("y");
    let said = fx.ed_said();
    assert!(
        said.contains("saving — uploading")
            && said.contains("Esc stops it · editing resumes when the save is done"),
        "{said}"
    );
    assert_eq!(fx.ed_bytes(), before, "no edit while it runs");
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "21 passes ran with the upload held"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    odd.held.store(false, Ordering::Relaxed);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xplain notes\n");
    assert!(
        fx.ed().view.editor().buffer().is_saved(),
        "{}",
        fx.ed_said()
    );
    assert!(fx.ed_said().contains("saved box:"), "{}", fx.ed_said());
    assert!(ep_left(&fx).is_empty(), "{:?}", ep_left(&fx));
}

/// ED-progress: Esc while a remote Save's upload is held stops it there — nothing was written:
/// the file as it was (its bytes and its time), no temp or link of the Save left beside it, the
/// editor still open with its edit, unsaved, and the status row saying it was stopped. F2 again
/// saves.
#[test]
fn ep2_esc_stops_a_remote_save_and_the_file_is_as_it_was() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    let then = mtime(&path);
    odd.held.store(true, Ordering::Relaxed);
    fx.key(Key::F2);
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "F2's pass waited for the held upload"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the upload reached the hold"
    );
    fx.key(Key::Escape);
    fx.ed_quiet();
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Esc stopped it while held"
    );
    assert!(fx.b.editing.is_some(), "Esc stops the Save, not the editor");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert_eq!(mtime(&path), then, "the file untouched");
    assert!(ep_left(&fx).is_empty(), "{:?}", ep_left(&fx));
    assert!(
        ep_staged(&fx).is_empty(),
        "no staged copy: {:?}",
        ep_staged(&fx)
    );
    assert_eq!(fx.ed_bytes(), b"xplain notes\n", "the edit stays");
    assert!(!fx.ed().view.editor().buffer().is_saved(), "unsaved");
    let said = fx.ed_said();
    assert!(
        said.contains("stopped: nothing was written; notes.txt is as it was"),
        "{said}"
    );
    odd.held.store(false, Ordering::Relaxed);
    fx.key(Key::F2);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xplain notes\n");
    assert!(fx.ed().view.editor().buffer().is_saved());
}

/// ED-progress (§9.2): the conflict dialog's Reload reads the remote file again on the editor's
/// worker — its read held, the passes go on and the line says so; Esc stops it, and the text,
/// the edit in it, is as it was.
#[test]
fn ep3_esc_stops_a_held_reload_and_the_text_is_as_it_was() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    std::fs::write(&path, "another writer\n").unwrap();
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed().view.asking(),
        "the conflict dialog: {}",
        fx.ed_said()
    );
    odd.held.store(true, Ordering::Relaxed);
    fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
    fx.drv.idle(&mut fx.b, 2);
    if fx.ed().view.asking() {
        // Reload's own question: the edits go.
        fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
        fx.drv.idle(&mut fx.b, 2);
    }
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Reload's pass waited for the held read"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the read reached the hold"
    );
    for _ in 0..10 {
        fx.drv.idle(&mut fx.b, 1);
    }
    let said = fx.ed_said();
    assert!(
        said.contains("reading notes.txt again — ") && said.contains("Esc stops it"),
        "{said}"
    );
    fx.key(Key::Escape);
    // The read goes on to its next chunk, where it stops.
    odd.held.store(false, Ordering::Relaxed);
    fx.ed_quiet();
    assert_eq!(fx.ed_bytes(), b"xplain notes\n", "the text as it was");
    assert!(!fx.ed().view.editor().buffer().is_saved(), "the edit kept");
    let said = fx.ed_said();
    assert!(
        said.contains("stopped: notes.txt was not read again — the text is as it was"),
        "{said}"
    );
}

/// ED-progress (§9.4): Ctrl/⌘+R on a clean remote editor reads the file again in place over the
/// editor's `Origin`, on its worker — held, the passes go on with the editor open, and Esc stops
/// it: the text as it was; again, not held, it lands in the same editor: the other writer's
/// text and the undo line.
#[test]
fn ep4_ctrl_r_reads_again_in_place_and_esc_leaves_the_text() {
    let (mut fx, odd, path) = ep_held_editor();
    std::fs::write(&path, "changed outside\n").unwrap();
    odd.held.store(true, Ordering::Relaxed);
    fx.drv.key(&mut fx.b, Key::R, command(false));
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Ctrl/⌘+R's pass waited for the held read"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "a whole read over the editor's Origin, held"
    );
    assert!(fx.b.editing.is_some(), "the editor stays while it reads");
    let said = fx.ed_said();
    assert!(said.contains("reading notes.txt again"), "{said}");
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::Relaxed);
    fx.ed_quiet();
    assert!(fx.b.editing.is_some());
    assert_eq!(fx.ed_bytes(), b"plain notes\n", "the text as it was");
    let said = fx.ed_said();
    assert!(
        said.contains("stopped: notes.txt was not read again"),
        "{said}"
    );
    fx.drv.key(&mut fx.b, Key::R, command(false));
    fx.ed_quiet();
    assert_eq!(fx.ed_bytes(), b"changed outside\n", "read again");
    let said = fx.ed_said();
    assert!(
        said.contains("undo history cleared — the file was read again"),
        "{said}"
    );
}

/// ED-progress (§9.6, 07 §10): an exit asked for while a Save runs waits for it, and none drops
/// it midway — F3 says so and goes once the Save lands; the window's close is refused until it
/// lands, then asked for again; the switch to another machine is held, waiting for that Save,
/// and goes once it has landed.
#[test]
fn ep6_f3_the_close_and_the_switch_wait_for_a_running_save() {
    let (mut fx, odd, path) = ep_held_editor();
    let held_save = |fx: &mut Fx, text: &str| {
        fx.typed(text);
        odd.held.store(true, Ordering::Relaxed);
        odd.holds.store(0, Ordering::Relaxed);
        fx.key(Key::F2);
        assert!(
            !odd.gave_up.load(Ordering::Relaxed),
            "F2's pass waited for the held upload"
        );
        assert!(
            ep_until(fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
            "the upload reached the hold"
        );
    };
    // F3.
    held_save(&mut fx, "a");
    fx.key(Key::F3);
    assert!(fx.b.editing.is_some(), "F3 waits for the Save");
    let said = fx.ed_said();
    assert!(
        said.contains("saving — ") && said.contains("· the editor goes on when the save is done"),
        "{said}"
    );
    odd.held.store(false, Ordering::Relaxed);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "aplain notes\n");
    assert!(fx.b.editing.is_none(), "then F3 goes");
    // The window's close.
    fx.ed_open("notes.txt");
    held_save(&mut fx, "b");
    fx.drv.take_viewport_commands();
    assert!(!fx.b.close_requested(), "the close waits for the Save");
    assert!(fx.b.editing.is_some());
    odd.held.store(false, Ordering::Relaxed);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "baplain notes\n");
    assert!(fx.drv.closed(), "then the close is asked for again");
    // The switch to another machine.
    fx.ed_open("notes.txt");
    held_save(&mut fx, "c");
    assert_eq!(fx.b.before_switch("other"), Before::Held);
    let waiting = fx.b.writing();
    assert!(
        waiting.as_deref().is_some_and(|w| w.contains("notes.txt")),
        "{waiting:?}"
    );
    odd.held.store(false, Ordering::Relaxed);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "cbaplain notes\n");
    assert!(fx.b.switch_due(), "the switch goes once the Save landed");
    assert_eq!(fx.b.before_switch("other"), Before::Go);
}

/// ED-progress (E23): Overwrite reads the file as it is now, into the backup folder, on the
/// editor's worker — its read held, Esc stops it: nothing was written, the other writer's
/// version as it was, the edit unsaved, and the line says so.
#[test]
fn ep8_esc_stops_overwrites_read_and_nothing_is_written() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    std::fs::write(&path, "another writer\n").unwrap();
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed().view.asking(),
        "the conflict dialog: {}",
        fx.ed_said()
    );
    odd.held.store(true, Ordering::Relaxed);
    fx.drv.click_text_on_top(&mut fx.b, "[ Overwrite ]");
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Overwrite's pass waited for the held read"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "Overwrite's read reached the hold"
    );
    // The line of a pass after the job got there.
    fx.drv.idle(&mut fx.b, 3);
    let said = fx.ed_said();
    assert!(
        said.contains("saving — reading the file as it is now") && said.contains("Esc stops it"),
        "{said}"
    );
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::Relaxed);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "another writer\n");
    assert!(ep_left(&fx).is_empty(), "{:?}", ep_left(&fx));
    assert_eq!(fx.ed_bytes(), b"xplain notes\n", "the edit stays");
    assert!(!fx.ed().view.editor().buffer().is_saved());
    let said = fx.ed_said();
    assert!(
        said.contains("stopped: nothing was written; notes.txt is as it was"),
        "{said}"
    );
}

/// ED-progress (07 §6): Esc while Save copy's upload is held stops it there — no copy beside the
/// file, nothing of its temp left, the file and the edit as they were, the line saying so.
#[test]
fn ep9_esc_stops_save_copys_upload() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    odd.held.store(true, Ordering::Relaxed);
    // File → Save copy.
    fx.key(Key::F10);
    fx.key(Key::F);
    fx.key(Key::C);
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Save copy's pass waited for the held upload"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the copy's upload reached the hold"
    );
    // The line of a pass after the job got there.
    fx.drv.idle(&mut fx.b, 3);
    let said = fx.ed_said();
    assert!(
        said.contains("saving — uploading") && said.contains("Esc stops it"),
        "{said}"
    );
    fx.key(Key::Escape);
    fx.ed_quiet();
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "Esc stopped it while held"
    );
    let copy = format!("{}/notes.edited.txt", fx.root);
    assert!(!Path::new(&copy).exists(), "no copy");
    assert!(ep_left(&fx).is_empty(), "{:?}", ep_left(&fx));
    assert!(
        ep_staged(&fx).is_empty(),
        "no staged copy: {:?}",
        ep_staged(&fx)
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert_eq!(fx.ed_bytes(), b"xplain notes\n", "the edit stays");
    assert!(!fx.ed().view.editor().buffer().is_saved());
    let said = fx.ed_said();
    assert!(
        said.contains("stopped: no copy was made; notes.txt is as it was"),
        "{said}"
    );
}

/// ED-progress: Esc mid-upload where the server then refuses to remove the Save's temp — the
/// Save says it stopped but names what is left (in the error colour), not "nothing was written";
/// the file itself as it was.
#[test]
fn ep10_a_stopped_save_whose_temp_stays_says_so() {
    let (mut fx, odd, path) = ep_held_editor();
    // Wide enough for the whole line: it names the temp's path.
    fx.drv.resize(4000.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.held.store(true, Ordering::Relaxed);
    odd.refuse_removes.store(true, Ordering::Relaxed);
    fx.key(Key::F2);
    assert!(
        !odd.gave_up.load(Ordering::Relaxed),
        "F2's pass waited for the held upload"
    );
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the upload reached the hold"
    );
    fx.key(Key::Escape);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    let left = ep_left(&fx);
    assert_eq!(left.len(), 1, "the temp stays: {left:?}");
    let said = fx.ed_said();
    assert!(
        said.contains("stopped, but") && said.contains("is left behind"),
        "{said}"
    );
    assert!(!said.contains("nothing was written"), "{said}");
}

/// ED-progress (§9.2, §9.4): a read again that Esc stopped lands nothing — even one whose last
/// chunk was read and hashed before Esc came (its result held: the tests' `hold_results`). The
/// conflict dialog's Reload, and Ctrl/⌘+R's Discard, both leave the text, its edit and its
/// journal as they were.
#[test]
fn ep11_a_read_stopped_after_its_last_chunk_lands_nothing() {
    for discard in [false, true] {
        let mut fx = fixture();
        fx.ed_open("notes.txt");
        fx.typed("x");
        let dir = ep_kept(&mut fx);
        let path = format!("{}/notes.txt", fx.root);
        std::fs::write(&path, "another writer\n").unwrap();
        if !discard {
            fx.key(Key::F2);
            fx.ed_quiet();
            assert!(fx.ed().view.asking(), "the conflict dialog");
        }
        fx.drv.idle(&mut fx.b, 2);
        let before = ep_journal(&dir);
        let gate = ep_hold(&mut fx);
        if discard {
            fx.drv.key(&mut fx.b, Key::R, command(false));
            fx.drv.idle(&mut fx.b, 2);
            fx.drv.click_text_on_top(&mut fx.b, "[ Discard ]");
        } else {
            fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
            fx.drv.idle(&mut fx.b, 2);
            // Reload's own question: the edits go.
            fx.drv.click_text_on_top(&mut fx.b, "[ Reload ]");
        }
        assert!(
            ep_until(&mut fx, |_| gate.reached.load(Ordering::SeqCst) > 0),
            "{discard}: the read done, its result held"
        );
        fx.key(Key::Escape);
        gate.on.store(false, Ordering::SeqCst);
        fx.ed_quiet();
        assert_eq!(
            fx.ed_bytes(),
            b"xplain notes\n",
            "{discard}: the text as it was"
        );
        assert!(!fx.ed().view.editor().buffer().is_saved(), "{discard}");
        assert_eq!(ep_journal(&dir), before, "{discard}: the journal as it was");
        let said = fx.ed_said();
        assert!(
            said.contains("stopped: notes.txt was not read again"),
            "{said}"
        );
    }
}

/// ED-progress: a Save whose worker panicked mid-way hands the session and the `Origin` back —
/// the line says so, the edit stays, unsaved — and the next F2 saves (the media window's
/// `a_save_after_a_worker_panicked_still_saves`).
#[test]
fn ep12_a_save_after_its_worker_panicked_still_saves() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    odd.panic_upload.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    fx.ed_quiet();
    let said = fx.ed_said();
    assert!(said.contains("the save stopped unexpectedly"), "{said}");
    assert_eq!(fx.ed_bytes(), b"xplain notes\n", "the edit stays");
    assert!(!fx.ed().view.editor().buffer().is_saved());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert!(
        ep_staged(&fx).is_empty(),
        "its staged copy gone: {:?}",
        ep_staged(&fx)
    );
    fx.key(Key::F2);
    fx.ed_quiet();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "xplain notes\n",
        "{}",
        fx.ed_said()
    );
    assert!(fx.ed().view.editor().buffer().is_saved());
}

/// ED-progress (E23): Overwrite stopped during its upload — after its read of the file as it is
/// now — leaves the baseline where it was: the next F2 asks again (the conflict dialog), never
/// writing over the other writer's version unasked.
#[test]
fn ep13_a_stopped_overwrite_leaves_the_baseline_and_f2_asks_again() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    std::fs::write(&path, "another writer\n").unwrap();
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(fx.ed().view.asking(), "the conflict dialog");
    odd.what.store(HOLD_UPLOADS, Ordering::SeqCst);
    odd.held.store(true, Ordering::SeqCst);
    fx.drv.click_text_on_top(&mut fx.b, "[ Overwrite ]");
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "Overwrite's upload reached the hold"
    );
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "another writer\n");
    let said = fx.ed_said();
    assert!(said.contains("stopped: nothing was written"), "{said}");
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed().view.asking(),
        "the conflict dialog again: {}",
        fx.ed_said()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "another writer\n");
}

/// ED-progress (07 §6): Save copy stopped mid-upload where the server then refuses to remove its
/// temp — the line names that temp, beside the file, in the error colour.
#[test]
fn ep14_a_stopped_save_copy_names_the_temp_it_left() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.drv.resize(4000.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.held.store(true, Ordering::SeqCst);
    odd.refuse_removes.store(true, Ordering::SeqCst);
    fx.key(Key::F10);
    fx.key(Key::F);
    fx.key(Key::C);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the copy's upload reached the hold"
    );
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    let left = ep_left(&fx);
    assert_eq!(left.len(), 1, "its temp stays: {left:?}");
    let said = fx.ed_said();
    assert!(
        said.contains("stopped, but") && said.contains(&left[0]) && said.contains("left beside"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert!(ep_staged(&fx).is_empty(), "{:?}", ep_staged(&fx));
}

/// ED-progress (§9.1): Esc during today's re-read before the rename (the link route: the link
/// made, the temp uploaded) cuts that read short — nothing was replaced, the link and the temp
/// removed, the staged copy gone, the line saying it stopped.
#[test]
fn ep15_esc_during_the_re_read_before_the_rename_cuts_it_short() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    odd.what.store(HOLD_READS, Ordering::SeqCst);
    odd.held.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the re-read reached the hold"
    );
    fx.drv.idle(&mut fx.b, 3);
    let said = fx.ed_said();
    assert!(
        said.contains("saving — re-reading the file") && said.contains("Esc stops it"),
        "{said}"
    );
    assert_eq!(
        ep_left(&fx).len(),
        2,
        "the temp and the link: {:?}",
        ep_left(&fx)
    );
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert!(ep_left(&fx).is_empty(), "{:?}", ep_left(&fx));
    assert!(ep_staged(&fx).is_empty(), "{:?}", ep_staged(&fx));
    let said = fx.ed_said();
    assert!(said.contains("stopped: nothing was written"), "{said}");
}

/// ED-progress: the same stop where the server refuses every removal — the line names both what
/// is left beside the file, the link and the temp, never "nothing was written" alone.
#[test]
fn ep16_a_stopped_save_names_its_link_and_its_temp_left() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.drv.resize(6000.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.what.store(HOLD_READS, Ordering::SeqCst);
    odd.held.store(true, Ordering::SeqCst);
    odd.refuse_removes.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the re-read reached the hold"
    );
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    let left = ep_left(&fx);
    assert_eq!(left.len(), 2, "{left:?}");
    let said = fx.ed_said();
    assert!(
        said.contains("stopped, but") && said.contains("are left beside"),
        "{said}"
    );
    for name in &left {
        assert!(said.contains(name.as_str()), "{name}: {said}");
    }
}

/// ED-progress (§9.1): Esc once the replace is done — during the link check after the rename —
/// is refused: the line says it can no longer be stopped, and the Save lands.
#[test]
fn ep17_esc_after_the_rename_is_refused() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    odd.what.store(HOLD_LINKS, Ordering::SeqCst);
    odd.held.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the link check reached the hold"
    );
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 3);
    let said = fx.ed_said();
    assert!(said.contains("it can no longer be stopped"), "{said}");
    assert!(!said.contains("stopping"), "{said}");
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xplain notes\n");
    assert!(
        fx.ed().view.editor().buffer().is_saved(),
        "{}",
        fx.ed_said()
    );
}

/// ED-progress (07 §10): the window going away while a Save runs hands it to the run's end, which
/// waits for it: the Save lands, and its session closes as the editor's would (nothing unsaved,
/// so no journal stays).
#[test]
fn ep19_a_save_outlives_its_window() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.typed("x");
    odd.held.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the upload reached the hold"
    );
    let left = fx.b.leftovers();
    let fresh = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: fx.root.clone(),
        cache: fx.cache.join("fresh"),
        state_dir: fx.cache.join("fresh-state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: None,
    });
    drop(std::mem::replace(&mut fx.b, fresh));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "plain notes\n",
        "still held"
    );
    odd.held.store(false, Ordering::SeqCst);
    left.finish();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xplain notes\n");
    let journals = crate::journal::this_files_journals(&fx.cache, "box", &path);
    assert!(journals.is_empty(), "{journals:?}");
}

/// ED-progress: Esc in the pass a Save lands in is the Save's (refused: it landed) — it never
/// leaves the editor.
#[test]
fn ep20_esc_in_the_pass_a_save_lands_stays() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.typed("x");
    let gate = ep_hold(&mut fx);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| gate.reached.load(Ordering::SeqCst) > 0),
        "the Save done, its result held"
    );
    gate.on.store(false, Ordering::SeqCst);
    // Its result sent, not yet taken: the next pass takes it, with Esc.
    std::thread::sleep(Duration::from_millis(100));
    fx.key(Key::Escape);
    fx.ed_quiet();
    assert!(fx.b.editing.is_some(), "Esc meant the Save");
    assert!(
        fx.ed().view.editor().buffer().is_saved(),
        "{}",
        fx.ed_said()
    );
}

/// ED-progress (§9.4): a change on disk while Save As…'s modal is up is not read in under it —
/// the modal writes the text as it is; once the modal closes the file is looked at again, and
/// read again then.
#[test]
fn ep21_no_re_read_under_save_as() {
    let mut fx = fixture();
    fx.ed_open("notes.txt");
    fx.key(Key::F7);
    fx.drv.idle(&mut fx.b, 2);
    let path = format!("{}/notes.txt", fx.root);
    std::fs::write(&path, "changed outside\n").unwrap();
    let ctx = fx.drv.ctx.clone();
    let dirs = vec![fx.root.clone()];
    fx.b.event(&ctx, BrowserEvent::FilesChanged { host: None, dirs });
    for _ in 0..5 {
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!fx.b.editing_busy(), "no read under the modal");
    assert_eq!(fx.ed_bytes(), b"plain notes\n", "the text as it was");
    fx.key(Key::Escape);
    fx.ed_quiet();
    assert_eq!(
        fx.ed_bytes(),
        b"changed outside\n",
        "read again once it closed"
    );
}

/// ED-progress (§9.1): Esc while a Save reconciles this session's cut-off Save (its record left
/// by a worker that panicked at the rename) — those reads are never cut short, so the settle
/// runs to its end, and the model's own check of the stop before the backup then ends the Save:
/// "stopped: nothing was written", never a bare red "cancelled".
#[test]
fn ep22_esc_during_the_settle_says_stopped() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.drv.resize(2400.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.panic_rename.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    fx.ed_quiet();
    assert!(
        fx.ed_said().contains("whether it landed is not known"),
        "{}",
        fx.ed_said()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert_eq!(
        ep_left(&fx).len(),
        2,
        "its temp and its link: {:?}",
        ep_left(&fx)
    );
    // The next Save reconciles that record first: its link hashed, held.
    odd.what.store(HOLD_LINKS, Ordering::SeqCst);
    odd.held.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the settle's read reached the hold"
    );
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    let said = fx.ed_said();
    assert!(
        said.contains("stopped: nothing was written; notes.txt is as it was"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert!(
        ep_left(&fx).is_empty(),
        "the settle removed them: {:?}",
        ep_left(&fx)
    );
    assert!(ep_staged(&fx).is_empty(), "{:?}", ep_staged(&fx));
}

/// ED-progress: a Save Esc stopped whose cleanup then panicked (at the removal of its temp) says
/// the panic, not the plain "stopped" — the stop is not known to be clean.
#[test]
fn ep23_a_panic_after_esc_is_said() {
    let (mut fx, odd, _path) = ep_held_editor();
    fx.drv.resize(2400.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.held.store(true, Ordering::SeqCst);
    odd.panic_remove.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the upload reached the hold"
    );
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    let said = fx.ed_said();
    assert!(said.contains("the save stopped unexpectedly"), "{said}");
    assert!(!said.contains("stopped: nothing was written"), "{said}");
}

/// ED-progress: a stopped Save whose staged copy cannot be removed from the cache keeps naming
/// it — nothing of it is left unnamed.
#[test]
fn ep24_a_staged_copy_that_stays_is_named() {
    use std::os::unix::fs::PermissionsExt as _;
    let (mut fx, odd, path) = ep_held_editor();
    fx.drv.resize(6000.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.held.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    assert!(
        ep_until(&mut fx, |_| odd.holds.load(Ordering::Relaxed) > 0),
        "the upload reached the hold"
    );
    let staged = ep_staged(&fx);
    assert_eq!(staged.len(), 1, "staged: {staged:?}");
    let folder = staged[0].parent().unwrap().to_path_buf();
    let mode = |m: u32| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(m));
    mode(0o500).unwrap();
    fx.key(Key::Escape);
    odd.held.store(false, Ordering::SeqCst);
    fx.ed_quiet();
    mode(0o700).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert_eq!(ep_staged(&fx), staged, "it stays");
    let said = fx.ed_said();
    let name = staged[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        said.contains("stopped: nothing was written") && said.contains(&name),
        "{name}: {said}"
    );
}

/// ED-progress: a Save that fails (the rename refused) where the server then refuses every
/// removal names what of it is left beside the file — its link and its temp — on the failure's
/// own line.
#[test]
fn ep25_a_failed_save_names_what_it_left() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.drv.resize(8000.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.fail_rename.store(true, Ordering::SeqCst);
    odd.refuse_removes.store(true, Ordering::SeqCst);
    fx.key(Key::F2);
    fx.ed_quiet();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    let left = ep_left(&fx);
    assert_eq!(left.len(), 2, "{left:?}");
    let said = fx.ed_said();
    assert!(
        said.contains("permission denied"),
        "the failure's own line: {said}"
    );
    assert!(said.contains("are left beside the file"), "{said}");
    for name in &left {
        assert!(said.contains(name.as_str()), "{name}: {said}");
    }
}

/// ED-progress (07 §6): Save copy whose worker panicked says so in Save copy's own words — no
/// record, nothing replaced — and the edit stays.
#[test]
fn ep26_save_copys_panic_is_said_as_a_copy() {
    let (mut fx, odd, path) = ep_held_editor();
    fx.drv.resize(2400.0, 640.0);
    fx.drv.idle(&mut fx.b, 2);
    fx.typed("x");
    odd.panic_upload.store(true, Ordering::SeqCst);
    fx.key(Key::F10);
    fx.key(Key::F);
    fx.key(Key::C);
    fx.ed_quiet();
    let said = fx.ed_said();
    assert!(
        said.contains("Save copy stopped unexpectedly") && said.contains("was not touched"),
        "{said}"
    );
    assert!(!said.contains("the next Save"), "{said}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    assert_eq!(fx.ed_bytes(), b"xplain notes\n");
}

// ---------------------------------------------------------------------------------------------
// ED-route (12 §11, E33, ER-1): the start `sopen <text file>` and `sopen --tui <text file>` make
// (`SOPEN_STATE` `edit=NAME;exit=editor`), through the browser kit — never a window.

impl Fx {
    /// The browser started as the command line starts it on `name` (12 §11): `edit=NAME` and
    /// `exit=editor`, then its folder listed.
    fn er_start(&mut self, state: &str) {
        self.b.scripted(&crate::gui::State::parse(state).unwrap());
        let root = self.root.clone();
        self.b.list(None, root, None, None);
    }

    fn er_asking(&self) -> bool {
        self.b.editing.as_ref().is_some_and(|e| e.view.asking())
    }
}

/// ER-1 (E33): a close prompt cancelled — Enter on its Cancel, or Esc — keeps the editor and
/// xtools; Discard then ends xtools, the file as it was.
#[test]
fn er1_a_cancelled_close_keeps_xtools_running() {
    let mut fx = fixture();
    fx.er_start("edit=notes.txt;exit=editor");
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    fx.typed("x");
    for cancel in [Key::Enter, Key::Escape] {
        fx.key(Key::Escape);
        fx.drv.idle(&mut fx.b, 2);
        assert!(fx.er_asking(), "the close prompt");
        fx.key(cancel);
        fx.drv.idle(&mut fx.b, 3);
        assert!(!fx.er_asking(), "{cancel:?} cancelled it");
        assert!(fx.b.editing.is_some(), "{cancel:?}: the editor stays");
        assert!(!fx.drv.closed(), "{cancel:?}: xtools keeps running");
        assert_eq!(fx.ed_bytes(), b"xplain notes\n");
    }
    // Discard, one left of Cancel: the edit goes and xtools ends with the editor.
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    fx.key(Key::ArrowLeft);
    fx.key(Key::Enter);
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.drv.closed(), "Discard ends xtools");
    let path = format!("{}/notes.txt", fx.root);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "plain notes\n");
}

/// ER-1 (E33): Save from the close prompt that fails (the rename refused) keeps the editor, its
/// edit and xtools — nothing ends with 0 while the edit is not saved; once the Save can land, the
/// same Esc, Save ends xtools with the file holding the edit.
#[test]
fn er1_a_failed_save_from_the_prompt_keeps_xtools_running() {
    let (connect, odd) = odd_fs("notes.txt", Odd::Held);
    let mut fx = fixture_with(Some("box"), connect, None);
    fx.er_start("edit=notes.txt;exit=editor");
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    let path = format!("{}/notes.txt", fx.root);
    fx.typed("x");
    odd.fail_rename.store(true, Ordering::SeqCst);
    let esc_then_save = |fx: &mut Fx| {
        fx.key(Key::Escape);
        fx.drv.idle(&mut fx.b, 2);
        assert!(fx.er_asking(), "the close prompt");
        // Save is the first of Save · Save As… · Discard · Cancel; the focus opens on Cancel.
        for _ in 0..3 {
            fx.key(Key::ArrowLeft);
        }
        fx.key(Key::Enter);
        fx.ed_quiet();
    };
    esc_then_save(&mut fx);
    assert!(fx.b.editing.is_some(), "the editor stays: {}", fx.ed_said());
    assert!(!fx.drv.closed(), "xtools keeps running");
    assert_eq!(fx.ed_bytes(), b"xplain notes\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "plain notes\n");
    odd.fail_rename.store(false, Ordering::SeqCst);
    esc_then_save(&mut fx);
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.drv.closed(), "a Save that lands ends xtools");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xplain notes\n");
}

/// ER-1 (E33): only the editor the start opens ends xtools. A start refused at once (`edit=` on a
/// file that is not text) or whose read fails opens none; an editor opened later by F4 is the
/// owner's, and Esc out of it leaves xtools running.
#[test]
fn er1_only_the_editor_the_start_opens_ends_xtools() {
    let mut fx = fixture();
    fx.er_start("edit=data.bin;exit=editor");
    fx.settle();
    assert!(fx.b.editing.is_none());
    assert!(
        fx.b.status_line().text.starts_with("data.bin is not text"),
        "{}",
        fx.b.status_line().text
    );
    fx.ed_open("notes.txt");
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.b.editing.is_none(), "Esc left the editor");
    assert!(!fx.drv.closed(), "an editor the start did not open");
    // The start's read fails (the connection drops): the next editor is not the start's either.
    let (connect, odd) = odd_fs("notes.txt", Odd::Fails);
    let mut fx = fixture_with(Some("box"), connect, None);
    odd.armed.store(true, Ordering::Relaxed);
    fx.er_start("edit=notes.txt;exit=editor");
    fx.ed_wait(|b| b.ed.reading.is_none() && b.ready());
    assert!(fx.b.editing.is_none(), "the read failed");
    fx.ed_open("zeta.md");
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.b.editing.is_none(), "Esc left the editor");
    assert!(!fx.drv.closed(), "an editor the start did not open");
}

/// EG-1 at an `edit=` start (12 §11; the audit's captures c136–c139): the editor opens before the
/// folder's git detection has answered — held here until it has — and the Git tab shows the
/// repository once it does, as F4 would have shown it; never `not in a git work tree` for good.
#[test]
fn eg1_edit_start_without_waiting_keeps_the_repository() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let repo = super::s2::small(&git);
    let top = repo.top().to_string();
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let local = repo.local();
    let held = gate.clone();
    let git_connect: GitConnect = Arc::new(move || {
        let (open, cv) = &*held;
        let open = open.lock().unwrap();
        // A ceiling for a test that fails before it opens the gate, never what decides the race.
        let _open = cv
            .wait_timeout_while(open, super::s2::HANG, |open| !*open)
            .unwrap();
        Ok(GitRunner::local(local.clone()))
    });
    let tmp = tempfile::tempdir().unwrap();
    let mut b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: top.clone(),
        cache: tmp.path().join("cache"),
        state_dir: tmp.path().join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: Some(git_connect),
    });
    b.scripted(&crate::gui::State::parse("edit=b.txt;exit=editor").unwrap());
    let mut drv = Driver::new(1000.0, 700.0);
    drv.until(&mut b, 20, |b| {
        b.editing.as_ref().is_some_and(|e| e.view.ready()) && b.git.asking.contains_key(&top)
    });
    let e = b.editing.as_ref().expect("the editor opened");
    assert_eq!(e.name, "b.txt");
    assert_eq!(e.layout.repo, None, "the detection has not answered yet");
    // The owner is on the Git tab already, its body `not in a git work tree` for now.
    drv.key(&mut b, Key::F6, Modifiers::NONE);
    drv.key(&mut b, Key::Tab, Modifiers::NONE);
    drv.idle(&mut b, 2);
    assert_eq!(b.editing.as_ref().unwrap().layout.tab, view::Tab::Git);
    assert!(!b.git.focus, "no panel to have the keys");
    // The detection answers: the Git tab's repository is the file's, with the keys.
    let (open, cv) = &*gate;
    *open.lock().unwrap() = true;
    cv.notify_all();
    drv.until(&mut b, 20, |b| b.git.detections.contains_key(&top));
    drv.idle(&mut b, 2);
    let e = b.editing.as_ref().expect("the editor stays");
    assert_eq!(
        e.layout.repo.as_deref(),
        Some(top.as_str()),
        "the file's repository"
    );
    assert_eq!(
        b.shown.clone().expect("a display"),
        [view::Content::Git(top.clone()), view::Content::Editor],
        "the Git tab shows the repository"
    );
    assert!(
        b.git.focus && b.git_focused().is_some(),
        "the keys in its panel"
    );
}

/// 07 §3 (E25, the audit's E25): after an edit to a document whose journal said `kept`, the row
/// says `unsaved — keeping…` until the journal is told and says that edit is kept — never `kept`
/// for an edit it does not hold yet. On the kit's clock, a pass is 1/60 s and the journal is told
/// at most every 250 ms.
#[test]
fn the_kept_label_says_keeping_after_an_edit_to_a_kept_document() {
    let mut fx = fixture_at(LARGE);
    fx.ed_open("notes.txt");
    fx.typed("a");
    let kept = |fx: &Fx| fx.ed_said().contains("unsaved — kept");
    assert!(ep_until(&mut fx, kept), "kept: {}", fx.ed_said());
    // The next edit, inside the 250 ms after the journal was told.
    fx.ed_pass(vec![Event::Text("b".into())]);
    fx.drv.idle(&mut fx.b, 2);
    let said = fx.ed_said();
    assert!(
        said.contains("unsaved — keeping…") && !said.contains("unsaved — kept"),
        "{said}"
    );
    // Told, and kept: `kept` again.
    assert!(ep_until(&mut fx, kept), "kept again: {}", fx.ed_said());
    assert_eq!(fx.ed_bytes(), b"abplain notes\n");
}

/// §9.5 (E25): the journal is told of every change within 250 ms — a second Backspace of a run
/// too, which joins the first's undo step and leaves the pieces' count and the add buffer as they
/// were (in the middle of the original: `plain` to `pla`) — so the row comes back to `kept` for
/// it, not `keeping…` for good.
#[test]
fn the_journal_is_told_of_a_second_backspace_of_a_run() {
    let mut fx = fixture_at(LARGE);
    fx.ed_open("notes.txt");
    for _ in 0..5 {
        fx.key(Key::ArrowRight);
    }
    let kept = |fx: &Fx| fx.ed_said().contains("unsaved — kept");
    fx.key(Key::Backspace);
    assert!(ep_until(&mut fx, kept), "kept: {}", fx.ed_said());
    let steps = fx.ed().view.editor().buffer().steps();
    let pieces = fx.ed().view.editor().buffer().pieces().len();
    fx.key(Key::Backspace);
    assert_eq!(fx.ed_bytes(), b"pla notes\n");
    let b = fx.ed().view.editor().buffer();
    assert_eq!((b.steps(), b.pieces().len()), (steps, pieces), "one run");
    assert!(ep_until(&mut fx, kept), "kept again: {}", fx.ed_said());
}

/// ER-1 (12 §11) in a folder that cannot be listed (`chmod 311`: entered, not read) holding a
/// readable text: the `edit=` start opens the editor on the path all the same — before, it waited
/// for an entry no listing would bring, and Ctrl+Q ended 0 with the file unedited — and Esc ends
/// xtools, `exit=editor` armed as usual; the typed and saved text is in the file. A listing that
/// lacks the entry (a name it does not show) opens it the same way.
#[test]
fn er1_an_edit_start_in_a_folder_that_cannot_be_listed_opens_the_editor() {
    use std::os::unix::fs::PermissionsExt as _;
    /// The folder readable again however the test leaves, so the temp dir goes.
    struct Readable(PathBuf);
    impl Drop for Readable {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(tmp.path()).unwrap().join("locked");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("f.txt"), "plain notes\n").unwrap();
    let _readable = Readable(dir.clone());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o311)).unwrap();
    if std::fs::read_dir(&dir).is_ok() {
        // Root reads any folder: nothing to show here.
        return;
    }
    let abs = dir.to_str().unwrap().to_string();
    let mut b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs,
        cache: tmp.path().join("cache"),
        state_dir: tmp.path().join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: None,
    });
    b.scripted(&crate::gui::State::parse("edit=f.txt;exit=editor").unwrap());
    let mut drv = Driver::new(1000.0, 700.0);
    drv.until(&mut b, 20, |b| {
        b.editing.as_ref().is_some_and(|e| e.view.ready()) || b.list_errors[b.active].is_some()
    });
    drv.until(&mut b, 20, |b| b.editing.is_some() && b.ready());
    assert_eq!(
        b.editing.as_ref().map(|e| e.name.as_str()),
        Some("f.txt"),
        "the editor on the path: {}",
        b.status_line().text
    );
    drv.frame(&mut b, vec![Event::Text("x".into())], Modifiers::NONE);
    drv.key(&mut b, Key::F2, Modifiers::NONE);
    drv.until(&mut b, 20, |b| b.ready());
    drv.idle(&mut b, 2);
    drv.key(&mut b, Key::Escape, Modifiers::NONE);
    drv.idle(&mut b, 3);
    assert!(drv.closed(), "Esc ends xtools: exit=editor");
    assert_eq!(
        std::fs::read_to_string(dir.join("f.txt")).unwrap(),
        "xplain notes\n"
    );
}

/// The `edit=` start's entry missing from a listing that did come (a name it does not show):
/// the editor opens on the path all the same, `exit=editor` armed; a name that names nothing
/// says the read's reason and opens nothing.
#[test]
fn er1_an_edit_start_the_listing_lacks_opens_on_the_path() {
    /// The start `state` taken, then a listing of the folder as it was listed before (`late.txt`,
    /// written since, not in it) handed to the browser.
    fn start_on_the_old_listing(fx: &mut Fx, state: &str) {
        fx.b.scripted(&crate::gui::State::parse(state).unwrap());
        let ctx = fx.drv.ctx.clone();
        let panel = &fx.b.panels[fx.b.active];
        let entries = (panel.entries.iter())
            .filter(|e| e.name != "..")
            .cloned()
            .collect();
        let listing = Listing {
            panel: Some(fx.b.active),
            dir: fx.root.clone(),
            select: None,
            keep: None,
            by: By::Key,
            top: None,
            _gone: Closed::new(),
            rx: mpsc::channel().1,
        };
        let free = panel.free;
        fx.b.listed(&ctx, listing, Ok((entries, free)));
    }
    let mut fx = fixture();
    // Listed, then the file appears: the listing the start acts on lacks it.
    std::fs::write(format!("{}/late.txt", fx.root), "late\n").unwrap();
    start_on_the_old_listing(&mut fx, "edit=late.txt;exit=editor");
    fx.ed_wait(|b| b.editing.is_some() && b.ready());
    assert_eq!(fx.ed().name, "late.txt");
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.drv.closed(), "exit=editor");
    // A name that names nothing: the read's reason on the status row, no editor, xtools runs on.
    let mut fx = fixture();
    start_on_the_old_listing(&mut fx, "edit=nothing.txt;exit=editor");
    fx.ed_wait(|b| b.ed.reading.is_none() && b.ready());
    assert!(fx.b.editing.is_none(), "no editor");
    let said = fx.b.status_line().text;
    assert!(
        said.contains("nothing.txt") && said.contains("No such file"),
        "{said}"
    );
    assert!(!fx.drv.closed(), "xtools runs on");
}
