//! F-ime-window's tests: the Korean input source in the editor of the window (12 E10, E20),
//! through the browser's own pass — the shell's input hook, `views_before`, `editing_before`, the
//! editor's keys and its draw — with a text file opened by F4. Hangul is typed the way the
//! platform sends it: winit 0.30.13's macOS view turns the input method's calls for each key into
//! `Ime` events, and between two passes egui-winit 0.37 acts on the pass's `PlatformOutput::ime`
//! ([`Mac`]). The input method is on while the editor's text or a text field has the keys, never
//! interrupted by a pass that moved nothing; it is off while a menu, an arming, Find's `Options:`
//! or a prompt waits for a letter (E10).

use super::*;
use crate::gui::cells;
use eframe::egui::output::IMEOutput;
use eframe::egui::ImeEvent;

fn preedit(text: &str) -> Event {
    let n = text.chars().count();
    Event::Ime(ImeEvent::Preedit {
        text: text.into(),
        active_range_chars: (n > 0).then_some(n..n),
    })
}

fn commit(text: &str) -> Event {
    Event::Ime(ImeEvent::Commit(text.into()))
}

/// What the input method does with a key in `interpretKeyEvents` (winit's `view.rs:460-475`):
/// marks text, inserts it, or hands the key back (`doCommandBySelector:`).
#[derive(Debug, Clone, Copy)]
enum Call {
    Mark(&'static str),
    Insert(&'static str),
    Command,
}

use Call::{Command as Back, Insert, Mark};

/// A key, the text it types without the input method, and the input method's calls for it.
type Stroke = (Key, &'static str, &'static [Call]);

/// `한글 ` on the 2-set (두벌식) Korean input source: G K S R M F, then Space. Each finished
/// syllable is inserted as the next key starts another, which is marked; Space inserts the
/// last one and then itself. (The calls are what a composing input method makes; Apple's own
/// order of them is not read here.)
const HANGUL: [Stroke; 7] = [
    (Key::G, "g", &[Mark("ㅎ")]),
    (Key::K, "k", &[Mark("하")]),
    (Key::S, "s", &[Mark("한")]),
    (Key::R, "r", &[Insert("한"), Mark("ㄱ")]),
    (Key::M, "m", &[Mark("그")]),
    (Key::F, "f", &[Mark("글")]),
    (Key::Space, " ", &[Insert("글"), Insert(" ")]),
];

/// winit 0.30.13's macOS view's input method state (`view.rs:47-62`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Disabled,
    Ground,
    Preedit,
    Committed,
}

/// The platform between the passes, as far as the input method goes: egui-winit 0.37's
/// `handle_platform_output` on each pass's `ime` (`src/lib.rs:1258-1283`) and winit 0.30.13's
/// macOS view (`src/platform_impl/macos/view.rs`) making the next pass's events of each key.
/// `heeds`: off, the input method stays allowed whatever the passes say — the events winit sends
/// while nothing interrupts it.
struct Mac {
    heeds: bool,
    /// egui-winit's `allow_ime`, and the view's `ime_allowed` with it.
    allowed: bool,
    /// The view's `marked_text`.
    marked: String,
    state: State,
    /// What egui-winit queued for the next pass.
    queued: Vec<Event>,
}

impl Mac {
    fn new(heeds: bool) -> Mac {
        Mac {
            heeds,
            allowed: !heeds,
            marked: String::new(),
            state: State::Disabled,
            queued: Vec::new(),
        }
    }

    /// After a pass (`lib.rs:1258-1283`): the input method allowed while `ime` is set; an
    /// interruption, asked for by a pass that did not toggle it, is off and on again.
    fn after(&mut self, ime: Option<&IMEOutput>) {
        if !self.heeds {
            return;
        }
        let allow = ime.is_some();
        let toggling = self.allowed != allow;
        if toggling {
            self.set_allowed(allow);
        }
        if ime.is_some_and(|i| !toggling && i.should_interrupt_composition) {
            self.set_allowed(false);
            self.set_allowed(true);
        }
    }

    /// `set_ime_allowed` (`view.rs:880-896`): off forgets the marked text. (The `Ime::Disabled`
    /// it queues egui-winit drops, `lib.rs:786`.)
    fn set_allowed(&mut self, on: bool) {
        if self.allowed == on {
            return;
        }
        self.allowed = on;
        if !on {
            self.marked.clear();
            self.state = State::Disabled;
        }
    }

    /// `keyDown:` (`view.rs:442-498`) of `key` with `mods`: the input method's `calls` while it
    /// is allowed; the key itself, with the text it types (`latin`), unless the input method took
    /// it (egui-winit's key then its text, `lib.rs:1155-1183`).
    fn down(&mut self, key: Key, mods: Modifiers, latin: &str, calls: &[Call]) {
        let old = self.state;
        let mut back = false;
        if self.allowed {
            for call in calls {
                match *call {
                    Mark(text) => self.mark(text),
                    Insert(text) => self.insert(text),
                    Back => back |= self.command(),
                }
            }
            if self.state == State::Committed {
                self.marked.clear();
            }
        }
        let had_ime_input = match self.state {
            State::Committed => {
                self.state = State::Ground;
                true
            }
            State::Preedit => true,
            now => now != old,
        };
        if !had_ime_input || back {
            self.queued.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: mods,
            });
            if !latin.is_empty() && !mods.command && !mods.ctrl {
                self.queued.push(Event::Text(latin.into()));
            }
        }
    }

    /// `keyUp:` (`view.rs:501-518`): a release only out of a composition.
    fn up(&mut self, key: Key, mods: Modifiers) {
        if matches!(self.state, State::Ground | State::Disabled) {
            self.queued.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers: mods,
            });
        }
    }

    /// `setMarkedText:` (`view.rs:270-335`).
    fn mark(&mut self, text: &str) {
        self.marked = text.to_string();
        self.state = match text.is_empty() {
            true => State::Ground,
            false => State::Preedit,
        };
        self.queued.push(preedit(text));
    }

    /// `insertText:` (`view.rs:393-416`): a commit only while there is marked text.
    fn insert(&mut self, text: &str) {
        let control = text.chars().next().is_some_and(char::is_control);
        if !self.marked.is_empty() && self.state != State::Disabled && !control {
            self.queued.push(preedit(""));
            self.queued.push(commit(text));
            self.state = State::Committed;
        }
    }

    /// `doCommandBySelector:` (`view.rs:421-437`): whether the key goes on to the window.
    fn command(&mut self) -> bool {
        if self.state == State::Committed {
            return false;
        }
        if !self.marked.is_empty() && self.state == State::Preedit {
            self.state = State::Ground;
        }
        true
    }
}

/// A pass as the test saw it: its events and what it put out for the input method.
struct Seen {
    events: Vec<Event>,
    ime: Option<IMEOutput>,
}

impl std::fmt::Debug for Seen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ime = self
            .ime
            .map(|i| (i.cursor_rect.min, i.should_interrupt_composition));
        write!(f, "{:?} → ime {ime:?}", self.events)
    }
}

impl Fx {
    /// F4 on `name`, the editor open and drawn; the platform as that pass left it.
    fn ime_open(&mut self, name: &str, mac: &mut Mac) {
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
    fn ime_pass(&mut self, mac: &mut Mac, seen: &mut Vec<Seen>) {
        let events = std::mem::take(&mut mac.queued);
        self.drv.frame(&mut self.b, events.clone(), Modifiers::NONE);
        let ime = self.drv.ime;
        mac.after(ime.as_ref());
        seen.push(Seen { events, ime });
    }

    /// Each stroke pressed, released and an idle pass after it.
    fn ime_type(&mut self, mac: &mut Mac, strokes: &[Stroke], seen: &mut Vec<Seen>) {
        for &(key, latin, calls) in strokes {
            mac.down(key, Modifiers::NONE, latin, calls);
            self.ime_pass(mac, seen);
            mac.up(key, Modifiers::NONE);
            self.ime_pass(mac, seen);
            self.ime_pass(mac, seen);
        }
    }

    /// A key the input method hands back, with `mods`: pressed, released, an idle pass.
    fn ime_key(&mut self, mac: &mut Mac, key: Key, mods: Modifiers, seen: &mut Vec<Seen>) {
        mac.down(key, mods, "", &[Back]);
        self.ime_pass(mac, seen);
        mac.up(key, mods);
        self.ime_pass(mac, seen);
        self.ime_pass(mac, seen);
    }

    fn ime_doc(&self) -> String {
        let (bytes, _) = self.b.editing_doc().expect("the editor is open");
        String::from_utf8(bytes).unwrap()
    }

    /// The screen as the terminal lays it out, a string per row.
    fn ime_rows(&self) -> Vec<String> {
        let layers = cells::layers(&self.drv.ctx);
        let grid = Grid::over(self.drv.ctx.content_rect());
        let screen = crate::gui::term::compose(&self.drv.ctx, &layers, grid.cols, grid.rows);
        (0..grid.rows)
            .map(|y| cells::row_text(&screen.buf, y).0)
            .collect()
    }
}

/// The passes, one a line.
fn listed(seen: &[Seen]) -> String {
    (seen.iter().enumerate())
        .map(|(n, s)| format!("{n:2}: {s:?}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The passes that interrupted the composition.
fn interrupting(seen: &[Seen]) -> Vec<usize> {
    (seen.iter().enumerate())
        .filter(|(_, s)| s.ime.is_some_and(|i| i.should_interrupt_composition))
        .map(|(n, _)| n)
        .collect()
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
