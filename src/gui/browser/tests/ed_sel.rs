//! ED-sel's window tests (`.prd/12-editor.md` §14 EB-9, E41): a selection and a marked block
//! through the browser's own pass — the editor's keys as the window sends them, Esc among them,
//! and Hangul committed by the input method as the platform sends it (the test kit's [`Mac`],
//! F-ime-window's helpers).

use super::*;
use crate::edit::arm::Backend;
use crate::edit::ops::Kind;
use crate::gui::browser::switch_state::{self, SwitchState};
use crate::gui::testkit::ime::{listed, Mac, HANGUL};

impl Fx {
    /// F4 on `name`, the editor open and drawn.
    fn sel_open(&mut self, name: &str) {
        self.select(name);
        self.drv.idle(&mut self.b, 12);
        self.settle();
        self.drv.idle(&mut self.b, 2);
        self.key(Key::F4);
        self.drv
            .until(&mut self.b, 20, |b| b.editing.is_some() && b.ready());
        self.drv.idle(&mut self.b, 2);
        assert!(self.b.editing.is_some(), "{name}: {}", self.b.status.text);
    }

    /// The range shown in the editor.
    fn sel_shown(&self) -> Option<std::ops::Range<u64>> {
        self.b
            .editing
            .as_ref()
            .expect("the editor")
            .view
            .editor()
            .shown()
    }

    fn sel_asking(&self) -> bool {
        self.b.editing.as_ref().is_some_and(|e| e.view.asking())
    }

    /// Shift+→ `n` times, as the window sends them.
    fn sel_extend(&mut self, n: usize) {
        for _ in 0..n {
            self.drv.key(&mut self.b, Key::ArrowRight, Modifiers::SHIFT);
        }
    }
}

/// E41: Esc with a selection ends it and does nothing else (before, it left the editor or
/// brought up the close prompt) — the editor stays, no prompt; a second Esc leaves, through the
/// close prompt when there are unsaved edits; F3 leaves with a selection shown.
#[test]
fn eb9_esc_ends_a_selection_and_does_not_leave() {
    let mut fx = fixture();
    fx.sel_open("notes.txt");
    fx.sel_extend(3);
    assert_eq!(fx.sel_shown(), Some(0..3));
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_some(), "Esc ended the selection only");
    assert_eq!(fx.sel_shown(), None);
    assert!(!fx.sel_asking());
    fx.key(Key::Escape);
    fx.settle();
    assert!(fx.b.editing.is_none(), "the second Esc leaves");
    // F3 leaves, a selection shown or not.
    fx.sel_open("notes.txt");
    fx.sel_extend(2);
    fx.key(Key::F3);
    fx.settle();
    assert!(fx.b.editing.is_none(), "F3 leaves");
    // Unsaved: Esc ends the selection, then the next Esc asks.
    fx.sel_open("notes.txt");
    fx.typed("x");
    fx.sel_extend(2);
    assert_eq!(fx.sel_shown(), Some(1..3));
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.editing.is_some() && !fx.sel_asking(), "no prompt yet");
    assert_eq!(fx.sel_shown(), None);
    fx.key(Key::Escape);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.sel_asking(), "the close prompt");
    assert_eq!(
        fx.b.editing_doc().map(|(d, _)| d),
        Some(b"xplain notes\n".to_vec())
    );
}

/// `state` through the switch's line (10 §7.4) — one line, read as the other side reads it —
/// given to a fresh window on `fx`'s folder as HOST's switched window is; passes until its
/// editor is open and drawn.
fn switched(fx: &Fx, state: &SwitchState) -> (Driver, Browser) {
    let line = state.line();
    let read = switch_state::read(&line, "laptop").expect("the other side reads it");
    let mut b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: fx.root.clone(),
        cache: fx.cache.clone(),
        state_dir: fx.cache.join("state"),
        launch: Arc::new(|abs: &str, _| Ok(abs.to_string())),
        git: None,
    });
    b.give_state(read).expect("this machine's state");
    let mut drv = Driver::new(1000.0, 700.0);
    drv.until(&mut b, 20, |b| b.editing.is_some() && b.ready());
    drv.idle(&mut b, 2);
    assert!(b.editing.is_some(), "the editor given: {line}");
    (drv, b)
}

/// The range a browser's editor shows, and its kind.
fn range_of(b: &Browser) -> Option<(std::ops::Range<u64>, Kind)> {
    let ed = b.editing.as_ref().expect("the editor").view.editor();
    ed.shown().zip(ed.sel().block.map(|b| b.kind))
}

/// E41 across the switch (10 §7.4; EW-1, EW-2): a marked block (Ctrl+K B, K) with the caret
/// moved off it stays a marked block from the window to the terminal and back in one process,
/// and goes through the switch's line to another window and back as one — a plain move and a
/// Backspace leave it, Ctrl+K Y deletes it; a selection comes back a selection, which typing
/// replaces.
#[test]
fn eb9_the_switch_carries_the_range_and_its_kind() {
    let mut fx = fixture();
    fx.sel_open("notes.txt");
    let ctrl = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };
    fx.drv.key(&mut fx.b, Key::K, ctrl);
    fx.drv.press_typed(&mut fx.b, Key::B, "b");
    for _ in 0..5 {
        fx.drv.key(&mut fx.b, Key::ArrowRight, Modifiers::NONE);
    }
    fx.drv.key(&mut fx.b, Key::K, ctrl);
    fx.drv.press_typed(&mut fx.b, Key::K, "k");
    fx.drv.key(&mut fx.b, Key::ArrowRight, Modifiers::NONE);
    fx.drv.key(&mut fx.b, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(range_of(&fx.b), Some((0..5, Kind::Marked)));
    // One process (EW-1): to the terminal and back, the same editor, its block of its kind.
    let mut term = Driver::new(1000.0, 700.0);
    crate::gui::mark_terminal(&term.ctx);
    term.idle(&mut fx.b, 3);
    let backend = |b: &Browser| b.editing.as_ref().map(|e| e.backend);
    assert_eq!(backend(&fx.b), Some(Backend::Terminal));
    assert_eq!(
        range_of(&fx.b),
        Some((0..5, Kind::Marked)),
        "in the terminal"
    );
    fx.drv.idle(&mut fx.b, 3);
    assert_eq!(backend(&fx.b), Some(Backend::Window));
    assert_eq!(
        range_of(&fx.b),
        Some((0..5, Kind::Marked)),
        "back in the window"
    );
    // Across machines (EW-2): there, and back.
    let state = fx.b.take_state(&fx.drv.ctx);
    let (there_drv, there) = switched(&fx, &state);
    assert_eq!(range_of(&there), Some((0..5, Kind::Marked)), "there");
    let back_state = there.take_state(&there_drv.ctx);
    drop((there_drv, there));
    let (mut drv, mut back) = switched(&fx, &back_state);
    assert_eq!(range_of(&back), Some((0..5, Kind::Marked)), "back");
    let caret = back.editing.as_ref().map(|e| e.view.editor().caret());
    assert_eq!(caret, Some(7), "the caret off it");
    drv.key(&mut back, Key::ArrowRight, Modifiers::NONE);
    drv.key(&mut back, Key::Backspace, Modifiers::NONE);
    assert_eq!(range_of(&back), Some((0..5, Kind::Marked)), "still marked");
    drv.key(&mut back, Key::K, ctrl);
    drv.press_typed(&mut back, Key::Y, "y");
    assert_eq!(
        back.editing_doc().map(|(d, _)| d),
        Some(b" ntes\n".to_vec())
    );
    // A selection: there and back, a selection still, which typing replaces.
    let mut fx = fixture();
    fx.sel_open("notes.txt");
    fx.sel_extend(3);
    let state = fx.b.take_state(&fx.drv.ctx);
    let (there_drv, there) = switched(&fx, &state);
    assert_eq!(range_of(&there), Some((0..3, Kind::Selection)), "there");
    let back_state = there.take_state(&there_drv.ctx);
    drop((there_drv, there));
    let (mut drv, mut back) = switched(&fx, &back_state);
    assert_eq!(range_of(&back), Some((0..3, Kind::Selection)), "back");
    drv.frame(&mut back, vec![Event::Text("X".into())], Modifiers::NONE);
    drv.idle(&mut back, 1);
    assert_eq!(
        back.editing_doc().map(|(d, _)| d),
        Some(b"Xin notes\n".to_vec())
    );
}

/// A marked block's markers cross the switch as they are: Ctrl+K B after the K's place (begin
/// 3, end 0) shows nothing and Ctrl+K Y deletes nothing, there and back too — the switch does
/// not put the ends in order and so make a block of them.
#[test]
fn eb9_the_switch_keeps_a_reversed_marked_block_as_it_is() {
    let mut fx = fixture();
    std::fs::write(format!("{}/abcdef.txt", fx.root), "abcdef\n").unwrap();
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    fx.sel_open("abcdef.txt");
    let ctrl = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };
    for _ in 0..3 {
        fx.drv.key(&mut fx.b, Key::ArrowRight, Modifiers::NONE);
    }
    fx.drv.key(&mut fx.b, Key::K, ctrl);
    fx.drv.press_typed(&mut fx.b, Key::B, "b");
    fx.drv.key(&mut fx.b, Key::Home, Modifiers::NONE);
    fx.drv.key(&mut fx.b, Key::K, ctrl);
    fx.drv.press_typed(&mut fx.b, Key::K, "k");
    let sel = |b: &Browser| b.editing.as_ref().map(|e| e.view.editor().sel());
    let before = sel(&fx.b).expect("the editor");
    let block = before.block.map(|b| (b.begin, b.end, b.hidden, b.kind));
    assert_eq!(
        (before.caret, block),
        (0, Some((3, 0, false, Kind::Marked)))
    );
    assert_eq!(fx.sel_shown(), None, "nothing shown");
    // There, and back: the same markers, nothing shown.
    let state = fx.b.take_state(&fx.drv.ctx);
    let (there_drv, there) = switched(&fx, &state);
    assert_eq!(sel(&there), Some(before), "there");
    let back_state = there.take_state(&there_drv.ctx);
    drop((there_drv, there));
    let (mut drv, mut back) = switched(&fx, &back_state);
    assert_eq!(sel(&back), Some(before), "back");
    assert_eq!(range_of(&back), None, "nothing shown");
    drv.key(&mut back, Key::K, ctrl);
    drv.press_typed(&mut back, Key::Y, "y");
    assert_eq!(
        back.editing_doc().map(|(d, _)| d),
        Some(b"abcdef\n".to_vec()),
        "Ctrl+K Y: nothing deleted"
    );
}

/// E41 with the input method (rule 4's "they are typing"): `한글 ` composed and committed over a
/// Shift selection replaces it — the first commit takes the selection, the rest follow it.
#[test]
fn eb9_hangul_committed_over_a_selection_replaces_it() {
    let mut fx = fixture();
    let mut mac = Mac::new(true);
    fx.ime_open("notes.txt", &mut mac);
    let mut seen = Vec::new();
    for _ in 0..5 {
        fx.ime_key(&mut mac, Key::ArrowRight, Modifiers::SHIFT, &mut seen);
    }
    assert_eq!(fx.sel_shown(), Some(0..5), "{}", listed(&seen));
    let before = fx.b.editing.as_ref().map(|e| e.view.editor().sel());
    fx.ime_type(&mut mac, &HANGUL, &mut seen);
    assert_eq!(fx.ime_doc(), "한글  notes\n", "{}", listed(&seen));
    assert_eq!(fx.sel_shown(), None);
    // One Undo: the text, the caret and the selection, a selection still.
    fx.ime_key(&mut mac, Key::Z, Modifiers::COMMAND, &mut seen);
    assert_eq!(fx.ime_doc(), "plain notes\n", "{}", listed(&seen));
    let after = fx.b.editing.as_ref().map(|e| e.view.editor().sel());
    assert_eq!(after, before);
    let after = after.expect("the editor");
    let block = after.block.map(|b| (b.begin, b.end, b.kind));
    assert_eq!((after.caret, block), (5, Some((0, 5, Kind::Selection))));
}
