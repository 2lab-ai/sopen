//! F-ime-window's tests: the Korean input source in the editor of the window (12 E10, E20),
//! through the browser's own pass — the shell's input hook, `views_before`, `editing_before`, the
//! editor's keys and its draw — with a text file opened by F4. Hangul is typed the way the
//! platform sends it: winit 0.30.13's macOS view turns the input method's calls for each key into
//! `Ime` events, and between two passes egui-winit 0.37 acts on the pass's `PlatformOutput::ime`
//! (the test kit's [`Mac`]). The input method is on while the editor's text or a text field has
//! the keys, never interrupted by a pass that moved nothing; it is off while a menu, an arming,
//! Find's `Options:` or a prompt waits for a letter (E10).

use super::*;
use crate::gui::cells;
use crate::gui::testkit::ime::{
    interrupting, listed, Back, Insert, Mac, Mark, Seen, Stroke, HANGUL,
};

impl Fx {
    /// F4 on `name`, the editor open and drawn; the platform as that pass left it.
    pub(super) fn ime_open(&mut self, name: &str, mac: &mut Mac) {
        self.select(name);
        self.drv.idle(&mut self.b, 12);
        self.settle();
        self.drv.idle(&mut self.b, 2);
        self.key(Key::F4);
        self.drv
            .until(&mut self.b, 20, |b| b.editing.is_some() && b.ready());
        self.drv.idle(&mut self.b, 2);
        assert!(self.b.editing.is_some(), "{name}: {}", self.b.status.text);
        mac.after(self.drv.ime.as_ref());
    }

    /// One pass with what the platform queued, then the platform hears its output.
    pub(super) fn ime_pass(&mut self, mac: &mut Mac, seen: &mut Vec<Seen>) {
        mac.pass(&mut self.drv, &mut self.b, seen);
    }

    /// Each stroke pressed, released and an idle pass after it.
    pub(super) fn ime_type(&mut self, mac: &mut Mac, strokes: &[Stroke], seen: &mut Vec<Seen>) {
        mac.type_in(&mut self.drv, &mut self.b, strokes, seen);
    }

    /// A key the input method hands back, with `mods`: pressed, released, an idle pass.
    pub(super) fn ime_key(
        &mut self,
        mac: &mut Mac,
        key: Key,
        mods: Modifiers,
        seen: &mut Vec<Seen>,
    ) {
        mac.down(key, mods, "", &[Back]);
        self.ime_pass(mac, seen);
        mac.up(key, mods);
        self.ime_pass(mac, seen);
        self.ime_pass(mac, seen);
    }

    pub(super) fn ime_doc(&self) -> String {
        let (bytes, _) = self.b.editing_doc().expect("the editor is open");
        String::from_utf8(bytes).unwrap()
    }

    /// The screen as the terminal lays it out, a string per row.
    pub(super) fn ime_rows(&self) -> Vec<String> {
        let layers = cells::layers(&self.drv.ctx);
        let grid = Grid::over(self.drv.ctx.content_rect());
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, grid.cols, grid.rows);
        (0..grid.rows)
            .map(|y| cells::row_text(&screen.buf, y).0)
            .collect()
    }
}

/// E20: `한글 ` as winit sends it while nothing interrupts the input method — each composition,
/// a commit with the next composition in one pass, Space's two commits, idle passes between the
/// keys — lands in the text before `plain notes`; every pass sets the input method's rectangle,
/// and no pass interrupts the composition (egui-winit turns that into the input method off and
/// on again, `lib.rs:1276-1283`).
#[test]
fn hangul_typed_in_the_editor_with_the_input_method_left_on() {
    let mut fx = fixture();
    let mut mac = Mac::new(false);
    fx.ime_open("notes.txt", &mut mac);
    let mut seen = Vec::new();
    fx.ime_type(&mut mac, &HANGUL, &mut seen);
    let all = listed(&seen);
    assert_eq!(fx.ime_doc(), "한글 plain notes\n", "{all}");
    assert!(seen.iter().all(|s| s.ime.is_some()), "{all}");
    assert_eq!(interrupting(&seen), Vec::<usize>::new(), "{all}");
}

/// E20 through the platform: each pass's output reaches winit as egui-winit hands it on, so an
/// interrupted composition loses winit's marked text, and the input method's next insert is no
/// commit (`view.rs:410-415`). `한글 ` lands, nothing stays on screen as a composition, and the
/// caret is after the space.
#[test]
fn hangul_typed_in_the_editor_through_egui_winit_and_winit() {
    let mut fx = fixture();
    let mut mac = Mac::new(true);
    fx.ime_open("notes.txt", &mut mac);
    let mut seen = Vec::new();
    fx.ime_type(&mut mac, &HANGUL, &mut seen);
    let all = listed(&seen);
    assert_eq!(fx.ime_doc(), "한글 plain notes\n", "{all}");
    let rows = fx.ime_rows();
    assert!(
        rows.iter().any(|r| r.contains("한글 plain notes")),
        "{rows:#?}"
    );
    // `한글 ` is five cells: the caret in the sixth.
    assert!(rows.iter().any(|r| r.contains(" 1:6 ")), "{rows:#?}");
    assert_eq!(interrupting(&seen), Vec::<usize>::new(), "{all}");
}

/// The sequence's other shapes, through the platform: Backspace inside a composition takes back
/// its jamo and leaves the text alone; two keys in one pass; a click in the text moves the caret,
/// and typing goes on there — the click's interruption, if any, is that pass's alone.
#[test]
fn backspace_two_keys_in_a_pass_and_a_click_through_the_platform() {
    let mut fx = fixture();
    let mut mac = Mac::new(true);
    fx.ime_open("notes.txt", &mut mac);
    let mut seen = Vec::new();
    // ㅎ, 하, then Backspace twice: 하 → ㅎ → nothing composing.
    fx.ime_type(&mut mac, &HANGUL[..2], &mut seen);
    let backspace: [Stroke; 2] = [
        (Key::Backspace, "", &[Mark("ㅎ")]),
        (Key::Backspace, "", &[Mark("")]),
    ];
    fx.ime_type(&mut mac, &backspace, &mut seen);
    assert_eq!(fx.ime_doc(), "plain notes\n", "{}", listed(&seen));
    // R and K in one pass (가), then Space.
    mac.down(Key::R, Modifiers::NONE, "r", &[Mark("ㄱ")]);
    mac.down(Key::K, Modifiers::NONE, "k", &[Mark("가")]);
    fx.ime_pass(&mut mac, &mut seen);
    mac.up(Key::R, Modifiers::NONE);
    mac.up(Key::K, Modifiers::NONE);
    fx.ime_pass(&mut mac, &mut seen);
    fx.ime_type(
        &mut mac,
        &[(Key::Space, " ", &[Insert("가"), Insert(" ")])],
        &mut seen,
    );
    let all = listed(&seen);
    assert_eq!(fx.ime_doc(), "가 plain notes\n", "{all}");
    let before_click = seen.len();
    // A click on the `n` of `notes`: 6 cells right of the caret (after `가` and a space).
    let caret = fx
        .drv
        .ime
        .expect("the input method's rectangle")
        .cursor_rect;
    let at = caret.center() + egui::vec2(6.0 * chrome::CELL.x, 0.0);
    for e in [
        Event::PointerMoved(at),
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ] {
        mac.queued.push(e);
        fx.ime_pass(&mut mac, &mut seen);
    }
    fx.ime_pass(&mut mac, &mut seen);
    fx.ime_type(&mut mac, &HANGUL[..3], &mut seen);
    fx.ime_type(
        &mut mac,
        &[(Key::Space, " ", &[Insert("한"), Insert(" ")])],
        &mut seen,
    );
    let all = listed(&seen);
    let doc = fx.ime_doc();
    assert!(doc.ends_with("plain 한 notes\n"), "{doc:?}\n{all}");
    let late: Vec<usize> = (interrupting(&seen).into_iter())
        .filter(|&n| n < before_click || n > before_click + 3)
        .collect();
    assert_eq!(late, Vec::<usize>::new(), "{all}");
}

/// E20 in the editor's own text fields — Find's `Find:` and `Replace:`, Go to's and Save As's
/// name — through the platform: `한글 ` is each one's text and not the document's, the field's
/// own rectangle is set on every pass, and no pass after the field took the keys interrupts.
#[test]
fn the_editors_fields_take_hangul_through_the_platform() {
    let cmd = crate::gui::testkit::command(false);
    // How each field is reached from the text, and what stands before the typing on its row
    // (Save As's name comes filled in).
    let fields = [
        ("Find", vec![(Key::F, cmd)], "Find:"),
        (
            "Replace",
            vec![(Key::F, cmd), (Key::Tab, Modifiers::NONE)],
            "Replace:",
        ),
        ("Go to", vec![(Key::G, cmd)], "Go to line:"),
        (
            "Save As",
            vec![(Key::F7, Modifiers::NONE)],
            "notes.edited.txt한글 ",
        ),
    ];
    for (what, reach, label) in fields {
        let mut fx = fixture();
        let mut mac = Mac::new(true);
        fx.ime_open("notes.txt", &mut mac);
        let mut seen = Vec::new();
        for (key, mods) in reach {
            fx.ime_key(&mut mac, key, mods, &mut seen);
        }
        let opened = seen.len();
        fx.ime_type(&mut mac, &HANGUL, &mut seen);
        let all = listed(&seen);
        assert_eq!(
            fx.ime_doc(),
            "plain notes\n",
            "{what}: the text alone\n{all}"
        );
        let rows = fx.ime_rows();
        let row = rows
            .iter()
            .find(|r| r.contains("한글 ") && r.contains(label));
        assert!(row.is_some(), "{what}: {rows:#?}\n{all}");
        let after = &seen[opened..];
        assert!(after.iter().all(|s| s.ime.is_some()), "{what}\n{all}");
        assert_eq!(interrupting(after), Vec::<usize>::new(), "{what}\n{all}");
    }
}

/// E10: while F10's menu, `^K`, Find's `Options:` or the close prompt waits for a letter, no
/// pass sets the input method's rectangle; once each is gone the text's is back.
#[test]
fn the_input_method_is_off_while_a_menu_an_arming_or_a_prompt_waits() {
    let cmd = crate::gui::testkit::command(false);
    let none = Modifiers::NONE;
    // Ctrl+K: Ctrl alone is a WordStar row's Ctrl on every platform (a Mac's ⌃ too).
    let ctrl = Modifiers::CTRL;
    // What opens each, and what closes it.
    let waits = [
        ("the menu", vec![(Key::F10, none)], (Key::Escape, none)),
        ("^K", vec![(Key::K, ctrl)], (Key::B, none)),
        (
            "Options:",
            vec![(Key::F, cmd), (Key::Tab, none), (Key::Tab, none)],
            (Key::Escape, none),
        ),
        // Over unsaved edits: the Hangul typed first.
        ("the close prompt", vec![(Key::Q, cmd)], (Key::Escape, none)),
    ];
    for (what, open, (close, mods)) in waits {
        let mut fx = fixture();
        let mut mac = Mac::new(true);
        fx.ime_open("notes.txt", &mut mac);
        let mut seen = Vec::new();
        fx.ime_type(&mut mac, &HANGUL, &mut seen);
        for (key, mods) in open {
            fx.ime_key(&mut mac, key, mods, &mut seen);
        }
        let waiting = seen.len();
        fx.ime_pass(&mut mac, &mut seen);
        fx.ime_pass(&mut mac, &mut seen);
        let all = listed(&seen);
        assert!(
            seen[waiting..].iter().all(|s| s.ime.is_none()),
            "{what}: the input method off\n{all}"
        );
        fx.ime_key(&mut mac, close, mods, &mut seen);
        fx.ime_pass(&mut mac, &mut seen);
        let all = listed(&seen);
        assert!(seen.last().unwrap().ime.is_some(), "{what}: back\n{all}");
    }
}

/// The other ways in, through the platform: F4 in the Enter viewer, and F4 in a git work tree —
/// on the Dir tab, then with the Git tab's panel showing and the keyboard back in the text (Esc).
/// `한글 ` lands each time and no pass after the editor settled interrupts.
#[test]
fn hangul_through_the_viewer_and_in_a_git_work_tree() {
    // The Enter viewer, then F4.
    let mut fx = fixture();
    let mut mac = Mac::new(true);
    fx.open("notes.txt");
    fx.key(Key::F4);
    fx.drv
        .until(&mut fx.b, 20, |b| b.editing.is_some() && b.ready());
    fx.drv.idle(&mut fx.b, 2);
    mac.after(fx.drv.ime.as_ref());
    let mut seen = Vec::new();
    fx.ime_type(&mut mac, &HANGUL, &mut seen);
    let all = listed(&seen);
    assert_eq!(fx.ime_doc(), "한글 plain notes\n", "the viewer's F4\n{all}");
    assert_eq!(interrupting(&seen), Vec::<usize>::new(), "{all}");
    // A git work tree.
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    let mut mac = Mac::new(true);
    g.fx.ime_open("b.txt", &mut mac);
    let before = g.fx.ime_doc();
    let mut seen = Vec::new();
    g.fx.ime_type(&mut mac, &HANGUL, &mut seen);
    let all = listed(&seen);
    assert_eq!(
        g.fx.ime_doc(),
        format!("한글 {before}"),
        "the Dir tab\n{all}"
    );
    assert_eq!(interrupting(&seen), Vec::<usize>::new(), "{all}");
    // F6 to the column, Tab to its Git tab, its panel up; Esc gives the text the keyboard.
    g.key(Key::F6);
    g.key(Key::Tab);
    g.until("the Git tab's panel", |b| {
        b.git_focused()
            .is_some_and(|i| !b.git.panels[i].view.rows().is_empty())
    });
    g.settle();
    g.key(Key::Escape);
    assert_eq!(
        g.fx.b.editing.as_ref().map(|e| (e.focus, e.layout.tab)),
        Some((editing::Focus::Text, view::Tab::Git))
    );
    mac.after(g.fx.drv.ime.as_ref());
    let mut seen = Vec::new();
    g.fx.ime_pass(&mut mac, &mut seen);
    g.fx.ime_pass(&mut mac, &mut seen);
    let settled = seen.len();
    g.fx.ime_type(&mut mac, &HANGUL, &mut seen);
    let all = listed(&seen);
    assert_eq!(
        g.fx.ime_doc(),
        format!("한글 한글 {before}"),
        "the Git tab showing\n{all}"
    );
    assert_eq!(interrupting(&seen[settled..]), Vec::<usize>::new(), "{all}");
}
