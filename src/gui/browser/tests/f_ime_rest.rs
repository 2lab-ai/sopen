//! F-ime-rest's tests: the rest of the Korean input source in the window (12 E20), through the
//! test kit's platform ([`Mac`]: winit 0.30.13's macOS view and egui-winit 0.37 between the
//! passes) and F-ime-window's editor helpers. A click while the editor's text composes, the text
//! leaving the keyboard mid-way, a field of the editor's over the text (Save As), the git panel's
//! Find — in the browser and on the editor's Git tab — and every other text field the browser
//! shows: each takes `한글 ` whole, no pass after it took the keys interrupts the composition, and
//! no composition is drawn where none is under way.

use super::s2::{small, Gx};
use super::*;
use crate::gui::cells::Cells;
use crate::gui::testkit::ime::{interrupting, listed, Back, Insert, Mac, Seen, Stroke, HANGUL};

/// The pointer at `at`, pressed and released there, a pass each; then an idle pass. `insert`: the
/// input method inserts what it composes as the button goes down (one model of a click, the other
/// being that it hears of none).
fn click(fx: &mut Fx, mac: &mut Mac, at: Pos2, insert: bool, seen: &mut Vec<Seen>) {
    if insert {
        let marked = mac.marked.clone();
        mac.insert(&marked);
    }
    mac.queued.push(Event::PointerMoved(at));
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    mac.queued.push(button(true));
    fx.ime_pass(mac, seen);
    mac.queued.push(button(false));
    fx.ime_pass(mac, seen);
    fx.ime_pass(mac, seen);
}

/// The centre of the cell `cells` right of the caret rectangle `caret`, in its row.
fn right_of(caret: egui::Rect, cells: f32) -> Pos2 {
    caret.center() + egui::vec2(cells * chrome::CELL.x, 0.0)
}

/// Whether any row shows `line` whole (the text's row, a number before it).
fn shows(fx: &Fx, line: &str) -> bool {
    fx.ime_rows().iter().any(|r| r.contains(line))
}

/// A click in the text while `하` is composed (12 E20). Two models of the platform, since the
/// window's view hands a click to no input method (`view.rs` `mouseDown:`): the input method
/// hears of none and goes on composing, its next key committing; or it inserts what it composes as
/// the button goes down. Either way the syllable lands once, no pass from the click on interrupts
/// the composition (egui-winit's off and on again makes winit forget its marked text, and the
/// commit after it is dropped, `view.rs:410-415`), and the text's row never shows a composition
/// winit no longer has.
#[test]
fn a_click_while_composing_keeps_the_syllable() {
    // (the input method inserts on the click, the key after it, the text then)
    let cases: [(bool, Stroke, &str); 2] = [
        (
            false,
            (Key::Space, " ", &[Insert("하"), Insert(" ")]),
            "plain no하 tes\n",
        ),
        (true, (Key::Space, " ", &[Insert(" ")]), "하plain  notes\n"),
    ];
    for (insert, after, want) in cases {
        let mut fx = fixture();
        let mut mac = Mac::new(true);
        fx.ime_open("notes.txt", &mut mac);
        let caret = fx.drv.ime.expect("the text's rectangle").cursor_rect;
        let mut seen = Vec::new();
        fx.ime_type(&mut mac, &HANGUL[..2], &mut seen);
        assert_eq!(mac.marked, "하", "{}", listed(&seen));
        let clicked = seen.len();
        // On the `t` of `notes`: eight cells right of where the caret was, before the composition.
        click(&mut fx, &mut mac, right_of(caret, 8.0), insert, &mut seen);
        let all = listed(&seen);
        if insert {
            // Committed at the caret it was composed at, and nothing composed on screen.
            assert!(shows(&fx, "1 하plain notes"), "{:#?}\n{all}", fx.ime_rows());
        } else {
            // Still composed: winit keeps its marked text, so the input method's next insert is a
            // commit.
            assert_eq!(mac.marked, "하", "the composition kept\n{all}");
        }
        fx.ime_type(&mut mac, &[after], &mut seen);
        let all = listed(&seen);
        assert_eq!(fx.ime_doc(), want, "insert {insert}\n{all}");
        assert!(shows(&fx, want.trim_end()), "{:#?}", fx.ime_rows());
        assert_eq!(
            interrupting(&seen[clicked..]),
            Vec::<usize>::new(),
            "insert {insert}\n{all}"
        );
    }
}

/// A composition the text gives up because the keyboard went elsewhere — a click in the column —
/// is gone with winit's marked text (egui-winit turns the input method off and drops winit's
/// `Disabled`, `lib.rs:786`): back in the text, no `하` is drawn at the caret, and the next key is
/// typed as itself.
#[test]
fn a_composition_left_for_the_column_is_not_drawn_again() {
    let mut fx = fixture();
    let mut mac = Mac::new(true);
    fx.ime_open("notes.txt", &mut mac);
    let caret = fx.drv.ime.expect("the text's rectangle").cursor_rect;
    let mut seen = Vec::new();
    fx.ime_type(&mut mac, &HANGUL[..2], &mut seen);
    // The column: its middle row, two cells in.
    let grid = Grid::over(fx.drv.ctx.content_rect());
    let column = grid.rect(Cells::new(2, grid.rows / 2, 1, 1)).center();
    click(&mut fx, &mut mac, column, false, &mut seen);
    assert_eq!(
        fx.b.editing.as_ref().map(|e| e.focus),
        Some(editing::Focus::Column)
    );
    assert_eq!(mac.marked, "", "{}", listed(&seen));
    click(&mut fx, &mut mac, right_of(caret, 8.0), false, &mut seen);
    let all = listed(&seen);
    assert_eq!(
        fx.b.editing.as_ref().map(|e| e.focus),
        Some(editing::Focus::Text)
    );
    assert!(shows(&fx, "plain notes"), "{:#?}\n{all}", fx.ime_rows());
    fx.ime_type(
        &mut mac,
        &[(Key::Space, " ", &[Insert("하"), Insert(" ")])],
        &mut seen,
    );
    let all = listed(&seen);
    assert_eq!(fx.ime_doc(), "plain no tes\n", "{all}");
    assert!(shows(&fx, "plain no tes"), "{:#?}\n{all}", fx.ime_rows());
}

/// Save As's name has the keys over the text (F7): what is composed there is drawn in the field
/// alone — the text's row stays `plain notes` while `하` is composed and after `한글 ` lands — and
/// the input method's rectangle is the field's, not the text's caret. Esc closes Save As, and the
/// text composes again: `한` lands in the document, no pass interrupting.
#[test]
fn save_as_composes_in_its_field_alone() {
    let mut fx = fixture();
    let mut mac = Mac::new(true);
    fx.ime_open("notes.txt", &mut mac);
    let caret = fx.drv.ime.expect("the text's rectangle").cursor_rect;
    let mut seen = Vec::new();
    fx.ime_key(&mut mac, Key::F7, Modifiers::NONE, &mut seen);
    fx.ime_type(&mut mac, &HANGUL[..2], &mut seen);
    let all = listed(&seen);
    let rows = fx.ime_rows();
    assert!(
        rows.iter().any(|r| r.contains("notes.edited.txt하")),
        "{rows:#?}\n{all}"
    );
    assert!(shows(&fx, "1 plain notes"), "{rows:#?}\n{all}");
    let ime = fx.drv.ime.expect("the field's rectangle");
    assert_ne!(ime.cursor_rect, caret, "{all}");
    fx.ime_type(&mut mac, &HANGUL[2..], &mut seen);
    let all = listed(&seen);
    let rows = fx.ime_rows();
    assert!(
        rows.iter().any(|r| r.contains("notes.edited.txt한글 ")),
        "{rows:#?}\n{all}"
    );
    assert!(shows(&fx, "1 plain notes"), "{rows:#?}\n{all}");
    assert_eq!(fx.ime_doc(), "plain notes\n", "{all}");
    fx.ime_key(&mut mac, Key::Escape, Modifiers::NONE, &mut seen);
    let rows = fx.ime_rows();
    assert!(
        !rows.iter().any(|r| r.contains(" Save As ")),
        "closed: {rows:#?}"
    );
    let closed = seen.len();
    fx.ime_type(&mut mac, &HANGUL[..3], &mut seen);
    let all = listed(&seen);
    assert!(shows(&fx, "1 한ain notes"), "composed at the caret\n{all}");
    fx.ime_type(
        &mut mac,
        &[(Key::Space, " ", &[Insert("한"), Insert(" ")])],
        &mut seen,
    );
    let all = listed(&seen);
    assert_eq!(fx.ime_doc(), "한 plain notes\n", "{all}");
    let after = &seen[closed..];
    assert!(after.iter().all(|s| s.ime.is_some()), "{all}");
    assert_eq!(interrupting(after), Vec::<usize>::new(), "{all}");
}

/// The passes that set the input method's rectangle on the row of the text's caret `caret`.
fn on_the_text(seen: &[Seen], caret: egui::Rect) -> Vec<usize> {
    (seen.iter().enumerate())
        .filter(|(_, s)| s.ime.is_some_and(|i| i.cursor_rect.min.y == caret.min.y))
        .map(|(n, _)| n)
        .collect()
}

/// A field of the window's holds the keys beside the editor (`up` while it does; the text's
/// first line `line`): `하` composed there, then a click in the edit window — the dialog's
/// backdrop, which cancels it. While the dialog holds the keys the text draws none of the field's
/// composition and no pass sets the input method's rectangle at it (12 E20, `set_covered`). The
/// keyboard is then `then`'s: the text's after a file operation's dialog, the press having given
/// it the keys; the Git tab's after a git dialog, which the keyboard followed until it closed
/// (`git_follow_dialog`), as before — a second click, which the dialog no longer covers, gives the
/// text the keys and the caret there. `한` composed in the text then lands in the document — its
/// first line `typed` — no pass of that typing interrupted.
fn a_field_beside_the_editor(
    fx: &mut Fx,
    mac: &mut Mac,
    caret: egui::Rect,
    (label, line, then, typed): (&str, &str, editing::Focus, &str),
    up: fn(&Fx) -> bool,
) {
    assert!(up(fx), "{label}: the dialog is up");
    let mut seen = Vec::new();
    fx.ime_type(mac, &HANGUL[..2], &mut seen);
    let shown = format!("1 {line}");
    assert!(shows(fx, &shown), "{label}: {:#?}", fx.ime_rows());
    // The passes that end with the dialog still up, the click's among them.
    let mut held: Vec<usize> = (0..seen.len()).collect();
    let at = right_of(caret, 8.0);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for events in [
        vec![Event::PointerMoved(at), button(true)],
        vec![button(false)],
        vec![],
    ] {
        mac.queued.extend(events);
        fx.ime_pass(mac, &mut seen);
        if up(fx) {
            held.push(seen.len() - 1);
        }
    }
    let all = listed(&seen);
    assert!(!up(fx), "{label}: the backdrop's click cancelled it\n{all}");
    let focus = fx.b.editing.as_ref().map(|e| e.focus);
    assert_eq!(focus, Some(then), "{label}\n{all}");
    assert!(shows(fx, &shown), "{label}: {:#?}\n{all}", fx.ime_rows());
    let set: Vec<usize> = on_the_text(&seen, caret)
        .into_iter()
        .filter(|n| held.contains(n))
        .collect();
    assert_eq!(set, Vec::<usize>::new(), "{label}: held {held:?}\n{all}");
    assert_eq!(interrupting(&seen[..2 * 3]), Vec::<usize>::new(), "{all}");
    if then != editing::Focus::Text {
        click(fx, mac, at, false, &mut seen);
        let focus = fx.b.editing.as_ref().map(|e| e.focus);
        assert_eq!(
            focus,
            Some(editing::Focus::Text),
            "{label}: the second click"
        );
    }
    let typing = seen.len();
    fx.ime_type(mac, &HANGUL[..3], &mut seen);
    fx.ime_type(
        mac,
        &[(Key::Space, " ", &[Insert("한"), Insert(" ")])],
        &mut seen,
    );
    let all = listed(&seen);
    assert_eq!(fx.ime_doc().lines().next(), Some(typed), "{label}\n{all}");
    let after = &seen[typing..];
    assert!(after.iter().all(|s| s.ime.is_some()), "{label}\n{all}");
    assert_eq!(interrupting(after), Vec::<usize>::new(), "{label}\n{all}");
}

/// The Dir column's own fields beside the editor (F6, then F7's new folder name or `+`'s
/// pattern): a file operation's dialog holds the keyboard over the editor (04 §5.1). F2's rename
/// in place has no backdrop and stays open through a click in the edit window: the click gives
/// the frame to the text, the keys stay the rename's, and `한글 ` typed then is the rename's
/// alone — the text draws none of it and no pass sets the rectangle at the text.
#[test]
fn an_ops_field_beside_the_editor_composes_alone() {
    let none = Modifiers::NONE;
    let fields: [(&str, (Key, Modifiers, &str)); 2] = [
        ("F7", (Key::F7, none, "")),
        ("+", (Key::Plus, Modifiers::SHIFT, "+")),
    ];
    for (what, (key, mods, latin)) in fields {
        let mut fx = fixture();
        let mut mac = Mac::new(true);
        fx.ime_open("notes.txt", &mut mac);
        let caret = fx.drv.ime.expect("the text's rectangle").cursor_rect;
        let mut seen = Vec::new();
        fx.ime_key(&mut mac, Key::F6, none, &mut seen);
        mac.down(key, mods, latin, &[Back]);
        fx.ime_pass(&mut mac, &mut seen);
        mac.up(key, mods);
        fx.ime_pass(&mut mac, &mut seen);
        fx.ime_pass(&mut mac, &mut seen);
        let up = |fx: &Fx| fx.b.ops.holds_keyboard();
        // The backdrop took the click: the caret where it was.
        let line = (what, "plain notes", editing::Focus::Text, "한 plain notes");
        a_field_beside_the_editor(&mut fx, &mut mac, caret, line, up);
    }
    let mut fx = fixture();
    let mut mac = Mac::new(true);
    fx.ime_open("notes.txt", &mut mac);
    let caret = fx.drv.ime.expect("the text's rectangle").cursor_rect;
    let mut seen = Vec::new();
    fx.ime_key(&mut mac, Key::F6, none, &mut seen);
    // The bar to main.rs (a letter, the input method off in the list), then F2.
    mac.down(Key::M, none, "m", &[Back]);
    fx.ime_pass(&mut mac, &mut seen);
    mac.up(Key::M, none);
    fx.ime_pass(&mut mac, &mut seen);
    fx.ime_key(&mut mac, Key::F2, none, &mut seen);
    assert!(fx.b.ops.holds_keyboard(), "the rename: {}", listed(&seen));
    click(&mut fx, &mut mac, right_of(caret, 8.0), false, &mut seen);
    assert!(fx.b.ops.holds_keyboard(), "still renaming");
    let typing = seen.len();
    fx.ime_type(&mut mac, &HANGUL, &mut seen);
    let all = listed(&seen);
    let rows = fx.ime_rows();
    // The click ended the stem's selection: the typing goes after it.
    assert!(
        rows.iter().any(|r| r.contains("│main한글 .rs")),
        "{rows:#?}\n{all}"
    );
    assert!(shows(&fx, "1 plain notes"), "{rows:#?}\n{all}");
    assert_eq!(fx.ime_doc(), "plain notes\n", "{all}");
    assert_eq!(on_the_text(&seen, caret), Vec::<usize>::new(), "{all}");
    let after = &seen[typing..];
    assert!(after.iter().all(|s| s.ime.is_some()), "{all}");
    assert_eq!(interrupting(after), Vec::<usize>::new(), "{all}");
}

/// A git dialog's field on the editor's Git tab (F7 on HEAD: a new branch's name).
#[test]
fn a_git_field_beside_the_editor_composes_alone() {
    let git = match crate::git::history::fixture::git() {
        Some(git) => git,
        None => return,
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    let mut mac = Mac::new(true);
    g.fx.ime_open("b.txt", &mut mac);
    let caret = g.fx.drv.ime.expect("the text's rectangle").cursor_rect;
    g.key(Key::F6);
    g.key(Key::Tab);
    g.until("the Git tab's panel", |b| {
        b.git_focused()
            .is_some_and(|i| !b.git.panels[i].view.rows().is_empty())
    });
    g.settle();
    g.bar_to("third");
    g.key(Key::F7);
    g.until_quiet("the branch dialog's reads");
    mac.after(g.fx.drv.ime.as_ref());
    let up = |fx: &Fx| fx.b.git_dialog_up(None);
    // The second click put the caret at the end of `two`.
    let line = ("F7 Branch", "two", editing::Focus::Column, "two한 ");
    a_field_beside_the_editor(&mut g.fx, &mut mac, caret, line, up);
}

impl Gx {
    /// The platform as the last pass left it.
    fn ime_mac(&mut self) -> Mac {
        let mut mac = Mac::new(true);
        mac.after(self.fx.drv.ime.as_ref());
        mac
    }

    /// `한글 ` typed into what `open` opened, through the platform: what each pass saw, and where
    /// the typing began.
    fn ime_field(&mut self, open: &[(Key, Modifiers)]) -> (Vec<Seen>, usize) {
        let mut mac = self.ime_mac();
        let mut seen = Vec::new();
        for &(key, mods) in open {
            self.fx.ime_key(&mut mac, key, mods, &mut seen);
        }
        self.until_quiet("the field's reads");
        mac.after(self.fx.drv.ime.as_ref());
        let opened = seen.len();
        self.fx.ime_type(&mut mac, &HANGUL, &mut seen);
        (seen, opened)
    }
}

/// `한글 ` typed into the git panel's Find (Cmd/Ctrl+F) where its panel has the keyboard: Find's
/// field holds the focus after every key, every pass sets its rectangle, and none interrupts —
/// the window's keyboard holder does not ask the focus back from Find, nor Find from it. Then
/// Esc, and the holder has the keyboard again.
fn git_find(g: &mut Gx) -> Vec<Seen> {
    let cmd = crate::gui::testkit::command(false);
    let mut mac = g.ime_mac();
    let mut seen = Vec::new();
    g.fx.ime_key(&mut mac, Key::F, cmd, &mut seen);
    let opened = seen.len();
    for stroke in HANGUL {
        g.fx.ime_type(&mut mac, &[stroke], &mut seen);
        let ctx = g.fx.drv.ctx.clone();
        assert!(g.view().find_has_keys(&ctx), "{}", listed(&seen));
    }
    let all = listed(&seen);
    assert_eq!(g.view().find_text(), Some("한글 "), "{all}");
    let after = &seen[opened..];
    assert!(after.iter().all(|s| s.ime.is_some()), "{all}");
    assert_eq!(interrupting(after), Vec::<usize>::new(), "{all}");
    g.fx.ime_key(&mut mac, Key::Escape, Modifiers::NONE, &mut seen);
    let focused = g.fx.drv.ctx.memory(|m| m.focused());
    assert_eq!(focused, Some(list_id()), "the holder has it again");
    seen
}

/// The git panel's Find beside the list.
#[test]
fn git_find_takes_hangul_in_the_browser() {
    let git = match crate::git::history::fixture::git() {
        Some(git) => git,
        None => return,
    };
    let mut g = Gx::new(small(&git));
    g.ready_in_git();
    git_find(&mut g);
    assert_eq!(g.view().find_text(), None, "Esc closed Find");
}

/// The same Find on the editor's Git tab (F4 in a work tree, F6, Tab), its panel having the
/// keyboard: the editor's keyboard holder leaves Find's field the focus, and the text is not
/// typed into. Esc there gives the text the keyboard (12 §6.3), Find left open.
#[test]
fn git_find_takes_hangul_on_the_editors_git_tab() {
    let git = match crate::git::history::fixture::git() {
        Some(git) => git,
        None => return,
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    let mut mac = Mac::new(true);
    g.fx.ime_open("b.txt", &mut mac);
    g.key(Key::F6);
    g.key(Key::Tab);
    g.until("the Git tab's panel", |b| {
        b.git_focused()
            .is_some_and(|i| !b.git.panels[i].view.rows().is_empty())
    });
    g.settle();
    let seen = git_find(&mut g);
    assert_eq!(
        g.fx.ime_doc(),
        "two\n",
        "the text untouched\n{}",
        listed(&seen)
    );
    let focus = g.fx.b.editing.as_ref().map(|e| e.focus);
    assert_eq!(focus, Some(editing::Focus::Text));
}

/// Every other text field of the git panel, through the platform: the filters' (Cmd/Ctrl+K),
/// the history search's (Cmd/Ctrl+Shift+F), a new branch's name (F7 on a commit) and a commit's
/// message (F2 on HEAD, Reword). `한글 ` is on the field's row, every pass sets a rectangle and none
/// interrupts once the field has the keys.
#[test]
fn the_git_panels_fields_take_hangul() {
    let git = match crate::git::history::fixture::git() {
        Some(git) => git,
        None => return,
    };
    let cmd = crate::gui::testkit::command(false);
    let shift = Modifiers { shift: true, ..cmd };
    let fields: [(&str, Vec<(Key, Modifiers)>); 4] = [
        ("the filters", vec![(Key::K, cmd)]),
        ("history search", vec![(Key::F, shift)]),
        ("a branch's name", vec![(Key::F7, Modifiers::NONE)]),
        ("a commit's message", vec![(Key::F2, Modifiers::NONE)]),
    ];
    for (what, open) in fields {
        let mut g = Gx::new(small(&git));
        g.ready_in_git();
        g.bar_to("third");
        let (seen, opened) = g.ime_field(&open);
        let all = listed(&seen);
        let rows = g.fx.ime_rows();
        assert!(
            rows.iter().any(|r| r.contains("한글 ")),
            "{what}: {rows:#?}\n{all}"
        );
        assert_eq!(g.view().find_text(), None, "{what}: no Find\n{all}");
        let after = &seen[opened..];
        assert!(after.iter().all(|s| s.ime.is_some()), "{what}\n{all}");
        assert_eq!(interrupting(after), Vec::<usize>::new(), "{what}\n{all}");
    }
}

/// The list's own fields, through the platform: F7's new folder name, F2's rename in place, F5's
/// destination and `+`'s pattern. `한글 ` is on the field's row, every pass sets a rectangle and
/// none interrupts once the field has the keys.
#[test]
fn the_lists_fields_take_hangul() {
    let none = Modifiers::NONE;
    // What is under the bar first, and the key (with its text) that opens the field.
    let fields: [(&str, &str, (Key, Modifiers, &str)); 4] = [
        ("F7", "notes.txt", (Key::F7, none, "")),
        ("F2", "notes.txt", (Key::F2, none, "")),
        ("F5", "notes.txt", (Key::F5, none, "")),
        ("+", "notes.txt", (Key::Plus, Modifiers::SHIFT, "+")),
    ];
    for (what, name, (key, mods, latin)) in fields {
        let mut fx = fixture();
        fx.select(name);
        fx.drv.idle(&mut fx.b, 12);
        fx.settle();
        let mut mac = Mac::new(true);
        mac.after(fx.drv.ime.as_ref());
        let mut seen = Vec::new();
        mac.down(key, mods, latin, &[Back]);
        fx.ime_pass(&mut mac, &mut seen);
        mac.up(key, mods);
        fx.ime_pass(&mut mac, &mut seen);
        fx.ime_pass(&mut mac, &mut seen);
        fx.settle();
        mac.after(fx.drv.ime.as_ref());
        let opened = seen.len();
        fx.ime_type(&mut mac, &HANGUL, &mut seen);
        let all = listed(&seen);
        let rows = fx.ime_rows();
        assert!(
            rows.iter().any(|r| r.contains("한글 ")),
            "{what}: {rows:#?}\n{all}"
        );
        let after = &seen[opened..];
        assert!(after.iter().all(|s| s.ime.is_some()), "{what}\n{all}");
        assert_eq!(interrupting(after), Vec::<usize>::new(), "{what}\n{all}");
    }
}
