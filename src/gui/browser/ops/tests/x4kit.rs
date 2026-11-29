//! X4-kit (10 §17): the dialog parts the git panel's dialogs need, in `ops::dialog` — a row of
//! choices, one of several or any of several, wrapped by cells; a message field of several rows,
//! Shift+Enter its new line and a plain Enter the dialog's, scrolling with its caret; a list
//! with a bar, its rows' keys at the right, scrolled with the bar; several fields and check
//! boxes in one dialog, Tab through them. Each in a stand-in host that lays a screen of cells
//! under the dialog, so a terminal (`term::compose` of the pass's layers) shows the window's
//! cells exactly; keys and clicks through the test kit, several in one pass where it matters.

use super::*;
use crate::gui::browser::keys::{self, Mods};
use crate::gui::cells::{Layer, Pen};
use crate::gui::term::{self, Screen};
use dialog::{choice_id, work, Bar, Input, Row, Rows, Wrapped};
use std::sync::Arc;

const CELL: Vec2 = chrome::CELL;

fn id(name: &str) -> egui::Id {
    egui::Id::unique(("sopen-x4kit", name))
}

/// One dialog over a screen of cells, and its controls' state.
struct Host {
    title: String,
    nominal: usize,
    parts: Vec<Part>,
    a: String,
    b: String,
    message: String,
    on: bool,
    also: bool,
    one: Option<usize>,
    any: Vec<bool>,
    bar: Bar,
    /// The first field and check box through `Inputs::field` and `check`, as the list's dialogs
    /// give theirs, instead of by their ids.
    legacy: bool,
    /// The host takes a plain Enter as the dialog's, as the git panel's dialogs do.
    takes_enter: bool,
    enters: usize,
    clicked: Vec<egui::Id>,
    chosen: Vec<usize>,
    controls: Vec<egui::Id>,
    covers: Vec<Cells>,
    /// The modal's rect, as egui keeps it.
    modal: Rect,
    /// The dialog is not shown (closed for a while).
    hidden: bool,
    /// The text the dialog left in each pass's input, for what is behind it.
    left: Vec<String>,
    /// The first row a report's rows that scroll show.
    report_top: usize,
    /// The clicks of a check box no input holds (`spare`).
    spare_clicks: usize,
    /// The keys the dialog left pressed in each pass's input.
    left_keys: Vec<Key>,
}

impl Host {
    fn new(title: &str, nominal: usize, parts: Vec<Part>) -> Self {
        Self {
            title: title.to_string(),
            nominal,
            parts,
            a: String::new(),
            b: String::new(),
            message: String::new(),
            on: false,
            also: false,
            one: None,
            any: vec![false; 8],
            bar: Bar::default(),
            legacy: false,
            takes_enter: true,
            enters: 0,
            clicked: vec![],
            chosen: vec![],
            controls: vec![],
            covers: vec![],
            modal: Rect::NOTHING,
            hidden: false,
            left: vec![],
            report_top: 0,
            spare_clicks: 0,
            left_keys: vec![],
        }
    }

    fn take_clicked(&mut self) -> Vec<egui::Id> {
        std::mem::take(&mut self.clicked)
    }
}

/// Every id a pass may say was clicked: the buttons, the check boxes, the choices, the list.
fn clickable() -> Vec<egui::Id> {
    let mut all = vec![id("ok"), id("cancel"), id("on"), id("also"), id("list")];
    for row in ["one", "any"] {
        all.extend((0..8).map(|k| choice_id(id(row), k)));
    }
    all
}

impl Window for Host {
    fn ui(&mut self, ui: &mut egui::Ui) {
        if self.hidden {
            return;
        }
        let ctx = ui.ctx().clone();
        // The dialog's Enter, taken exactly, without Shift (the git panel's `keys::take`).
        if self.takes_enter && ctx.input_mut(|i| keys::take(i, Key::Enter, Mods::None)) {
            self.enters += 1;
        }
        let grid = dialog::grid(&ctx);
        let layout = dialog::layout(grid, &self.title, self.nominal, &self.parts);
        // The screen under it, the cells it covers blanked first (cells.rs's rule).
        let body = Pen::new(chrome::PALETTE.text, chrome::PALETTE.back);
        let mut under = Buffer::empty(grid.all());
        cells::fill(&mut under, grid.all(), body);
        let words = "한글 under ".repeat(20);
        for y in 0..grid.rows {
            cells::put(&mut under, 0, y, &words, usize::from(grid.cols), body);
        }
        self.covers = layout.covers();
        for c in &self.covers {
            cells::fill(&mut under, *c, body);
        }
        cells::paint(ui.painter(), grid.origin, &under, None);
        let mut by_id = vec![
            (id("b"), Input::Text(&mut self.b)),
            (id("message"), Input::Text(&mut self.message)),
            (id("also"), Input::Check(&mut self.also)),
            (id("one"), Input::One(&mut self.one)),
            (id("any"), Input::Any(&mut self.any)),
            (id("list"), Input::List(&mut self.bar)),
        ];
        let (mut field, mut check) = (None, None);
        if self.legacy {
            field = Some(&mut self.a);
            check = Some(&mut self.on);
        } else {
            by_id.push((id("a"), Input::Text(&mut self.a)));
            by_id.push((id("on"), Input::Check(&mut self.on)));
        }
        let inputs = Inputs {
            field,
            check,
            top: Some(&mut self.report_top),
            by_id,
        };
        let shown = dialog::show(&ctx, id("dialog"), &layout, inputs);
        for c in clickable() {
            self.clicked.extend(std::iter::repeat_n(c, shown.clicks(c)));
        }
        self.chosen.extend(shown.chosen(id("list")));
        self.spare_clicks += shown.clicks(id("spare"));
        self.left_keys.extend(ctx.input(|i| {
            (i.events.iter())
                .filter_map(|e| match e {
                    Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
                .collect::<Vec<_>>()
        }));
        self.controls = shown.controls;
        self.modal = shown.modal.response.rect;
        self.left.extend(ctx.input(|i| {
            (i.events.iter())
                .filter_map(|e| match e {
                    Event::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        }));
    }

    fn ready(&self) -> bool {
        true
    }
}

fn buttons() -> Part {
    Part::Buttons(vec![
        Button::new("Run", id("ok")),
        Button::new("Cancel", id("cancel")),
    ])
}

fn one_of(label: &str, choices: &[&str]) -> Part {
    Part::Choices {
        label: label.to_string(),
        id: id("one"),
        choices: choices.iter().map(|c| c.to_string()).collect(),
        many: false,
    }
}

fn any_of(label: &str, choices: &[&str]) -> Part {
    Part::Choices {
        label: label.to_string(),
        id: id("any"),
        choices: choices.iter().map(|c| c.to_string()).collect(),
        many: true,
    }
}

fn message(label: &str, rows: u16) -> Part {
    Part::Message {
        label: label.to_string(),
        id: id("message"),
        rows,
    }
}

fn list(rows: &[(&str, &str)], most: u16) -> Part {
    Part::List {
        rows: Rows::new(rows.iter().map(|(l, k)| Row::new(l, k)).collect()),
        id: id("list"),
        most,
    }
}

fn field(label: &str, name: &str) -> Part {
    Part::Field {
        label: label.to_string(),
        id: id(name),
    }
}

fn check(label: &str, name: &str) -> Part {
    Part::Check {
        label: label.to_string(),
        id: id(name),
    }
}

/// A key pressed, with its physical key, and no release.
fn down(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn focus(drv: &mut Driver, h: &mut Host, on: egui::Id) {
    drv.ctx.memory_mut(|m| m.request_focus(on));
    drv.idle(h, 2);
}

fn focused(drv: &Driver) -> Option<egui::Id> {
    drv.ctx.memory(|m| m.focused())
}

/// The window's grid in cells.
fn size(drv: &Driver) -> (u16, u16) {
    let r = drv.ctx.content_rect();
    ((r.width() / CELL.x) as u16, (r.height() / CELL.y) as u16)
}

/// The dialog's layer: the one whose rows hold its title.
fn boxed(drv: &Driver, title: &str) -> Arc<Layer> {
    let layers = cells::layers(&drv.ctx);
    (layers.into_iter())
        .find(|l| {
            let a = l.buf.area;
            (a.top()..a.bottom()).any(|y| cells::row_text(&l.buf, y).0.contains(title))
        })
        .unwrap_or_else(|| panic!("no layer titled {title:?}"))
}

/// Row `y` of the dialog's layer, from the box's left border.
fn row(l: &Layer, y: u16) -> String {
    cells::row_text(&l.buf, y).0
}

fn rows(l: &Layer) -> Vec<String> {
    let a = l.buf.area;
    (a.top()..a.bottom()).map(|y| row(l, y)).collect()
}

/// Where `text` stands in the dialog's layer (its first place).
fn place(l: &Arc<Layer>, text: &str) -> Cells {
    let hits = cells::find(std::slice::from_ref(l), text);
    hits.first()
        .unwrap_or_else(|| panic!("{text:?} not in {:#?}", rows(l)))
        .cells
}

/// The symbol of cell (`x`, `y`) of the layer (a wide glyph's second cell: none).
fn symbol_at(l: &Layer, x: u16, y: u16) -> String {
    let a = l.buf.area;
    l.seen()[usize::from(y - a.y)][usize::from(x - a.x)]
        .symbol
        .clone()
}

/// The colours of cell (`x`, `y`) of the layer.
fn pen_at(l: &Layer, x: u16, y: u16) -> (Option<Color32>, Option<Color32>) {
    let a = l.buf.area;
    let seen = &l.seen()[usize::from(y - a.y)][usize::from(x - a.x)];
    (seen.fg, seen.bg)
}

fn bar_pen() -> (Option<Color32>, Option<Color32>) {
    let p = chrome::PALETTE;
    (Some(p.bar_text), Some(p.bar))
}

fn field_pen() -> (Option<Color32>, Option<Color32>) {
    (Some(chrome::PALETTE.field_text), Some(chrome::cga::BLACK))
}

fn text_pen() -> (Option<Color32>, Option<Color32>) {
    let p = chrome::PALETTE;
    (Some(p.dialog_text), Some(p.dialog_back))
}

/// The middle of cell (`x`, `y`) in points.
fn at_cell(x: u16, y: u16) -> Pos2 {
    Pos2::new((f32::from(x) + 0.5) * CELL.x, (f32::from(y) + 0.5) * CELL.y)
}

/// What a terminal shows of the pass (`term::compose`), every cell the window's: per cell the
/// last layer painted there (one whose cell has no colour of its own lets the one under show),
/// the same character, foreground and background, and the same caret; no hand-off box.
fn same_in_a_terminal(drv: &Driver) -> Screen {
    let layers = cells::layers(&drv.ctx);
    let (cols, rows) = size(drv);
    let screen = term::compose(&drv.ctx, &layers, cols, rows);
    assert_eq!(screen.hand_offs, vec![], "every cell is the window's");
    for y in 0..rows {
        for x in 0..cols {
            let at = Position::new(x, y);
            let want = (layers.iter().rev())
                .find(|l| {
                    l.buf.area.contains(at)
                        && !matches!(l.buf[at].bg, ratatui_core::style::Color::Reset)
                })
                .map(|l| &l.buf[at])
                .expect("a layer under every cell");
            let got = &screen.buf[at];
            assert_eq!(
                (want.symbol(), want.fg, want.bg),
                (got.symbol(), got.fg, got.bg),
                "cell {x},{y}"
            );
        }
    }
    let caret = layers.iter().rev().find_map(|l| l.caret);
    assert_eq!(screen.caret, caret, "the caret's cell");
    screen
}

fn screen_rows(s: &Screen) -> Vec<String> {
    let a = s.buf.area;
    (a.top()..a.bottom())
        .map(|y| cells::row_text(&s.buf, y).0)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Every part in both backends.

/// Every part of the kit in one dialog: two fields, two check boxes, a row of one of several
/// and one of any of several, a message field and a list — Hangul in labels, choices, the text
/// and the rows.
fn every_part() -> Host {
    let parts = vec![
        field("이름", "a"),
        field("Email", "b"),
        check("Sign off", "on"),
        check("한글 확인", "also"),
        one_of("브랜치", &["메인", "dev", "release"]),
        any_of("Show", &["Tags", "Stashes", "Remotes"]),
        message("Message", 3),
        list(
            &[
                ("Check out…", "F5"),
                ("한글 항목", "F6"),
                ("Reset…", ""),
                ("Tag…", "F7"),
                ("Branch…", "F8"),
            ],
            3,
        ),
        buttons(),
    ];
    let mut h = Host::new("Commit", 50, parts);
    h.a = "홍길동".into();
    h.b = "z@example.org".into();
    h.on = true;
    h.one = Some(0);
    h.any[0] = true;
    h.any[2] = true;
    h.message = "제목 줄\n\n본문 한글".into();
    h.bar = Bar { at: 1, top: 0 };
    h
}

/// Each part is cells in the window and the same cells in a terminal: the choices with their
/// marks — `(•)` the chosen one of several, `[X]` each on of any of several — the message's
/// rows in white on black, the list's rows with their keys at the right and the bar's row in
/// the bar's colours, the focused field's caret.
#[test]
fn x4kit_every_part_is_the_same_cells_in_a_terminal() {
    let mut h = every_part();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("a"));
    let l = boxed(&drv, "Commit");
    let all = rows(&l).join("\n");
    for text in [
        "(•) 메인",
        "( ) dev",
        "( ) release",
        "[X] Tags",
        "[ ] Stashes",
        "[X] Remotes",
        "[X] Sign off",
        "[ ] 한글 확인",
        "Message",
        "제목 줄",
        "본문 한글",
        "Check out…",
        "한글 항목",
        "Reset…",
    ] {
        assert!(all.contains(text), "{text:?} not in the dialog: {all}");
    }
    assert!(!all.contains("Tag…"), "the list shows 3 rows: {all}");
    // The list's keys at its right edge, a blank after them; the bar's row in its colours.
    let first = place(&l, "Check out…");
    let key = place(&l, "F5");
    let inside_right = first.x - 1 + 50;
    assert_eq!(key.right(), inside_right - 1, "{all}");
    let bar = place(&l, "한글 항목");
    assert_eq!(pen_at(&l, bar.x, bar.y), bar_pen());
    assert_eq!(pen_at(&l, bar.x - 1, bar.y), bar_pen(), "the bar's blank");
    assert_eq!(pen_at(&l, first.x, first.y), text_pen());
    // The message's rows: white on black from the box's inside left.
    let subject = place(&l, "제목 줄");
    assert_eq!(pen_at(&l, subject.x, subject.y), field_pen());
    assert_eq!(
        pen_at(&l, subject.x, subject.y + 1),
        field_pen(),
        "an empty row"
    );
    let screen = same_in_a_terminal(&drv);
    assert!(screen.caret.is_some(), "the field's caret");
    let shown = screen_rows(&screen).join("\n");
    assert!(
        shown.contains("(•) 메인") && shown.contains("본문 한글"),
        "{shown}"
    );
}

/// In an ambiguous-wide terminal the chosen choice's `•` is §10's `.`, written at the source,
/// and the cells are still the window's.
#[test]
fn x4kit_an_ambiguous_wide_terminal_reads_the_chosen_choice_as_a_dot() {
    let mut h = every_part();
    let mut drv = Driver::new(640.0, 400.0);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Commit");
    let all = rows(&l).join("\n");
    assert!(all.contains("(.) 메인"), "{all}");
    assert!(!all.contains('•'), "{all}");
    same_in_a_terminal(&drv);
}

/// A row of choices wraps by cells: on a narrow window a choice that does not fit goes to the
/// next row — under the first choice when the label leaves room for the widest there, else at
/// the row's start; a Hangul choice wraps whole.
#[test]
fn x4kit_a_row_of_choices_wraps_by_cells() {
    let parts = vec![
        one_of(
            "On conflicts prefer",
            &["nothing", "ours", "theirs", "한글한글한글"],
        ),
        any_of("Parent", &["1", "2", "3", "4", "5", "6"]),
    ];
    let mut h = Host::new("Merge", 20, parts);
    let mut drv = Driver::new(320.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Merge");
    let head = place(&l, "On conflicts prefer");
    let x0 = head.x;
    // 40 columns: 32 inside. The label takes 20 cells, the widest choice 16: no room for it
    // after the label, so the rows after the first start at the row's start.
    assert_eq!(place(&l, "( ) nothing").x, x0 + 20);
    let ours = place(&l, "( ) ours");
    assert_eq!((ours.x, ours.y), (x0, head.y + 1));
    let theirs = place(&l, "( ) theirs");
    assert_eq!((theirs.x, theirs.y), (x0 + 10, head.y + 1));
    let hangul = place(&l, "( ) 한글한글한글");
    assert_eq!((hangul.x, hangul.y, hangul.width), (x0, head.y + 2, 16));
    // "Parent " leaves room for every choice: the next row starts under the first one.
    let parent = place(&l, "Parent");
    assert_eq!(parent.y, head.y + 3);
    assert_eq!(place(&l, "[ ] 1").x, x0 + 7);
    let four = place(&l, "[ ] 4");
    assert_eq!((four.x, four.y), (x0 + 7, parent.y + 1));
    same_in_a_terminal(&drv);
}

// ---------------------------------------------------------------------------------------------
// The keyboard.

fn tab_dialog() -> Host {
    let parts = vec![
        field("Name", "a"),
        field("Email", "b"),
        check("Sign off", "on"),
        one_of("How", &["merge", "rebase", "only"]),
        message("Message", 3),
        list(&[("one", ""), ("two", ""), ("three", "")], 3),
        buttons(),
    ];
    Host::new("Tab", 50, parts)
}

/// Tab goes through every control in the order of the parts — the fields, the check box, each
/// choice, the message field, the list, the buttons — and Shift+Tab back; the pass says the
/// same order of its controls.
#[test]
fn x4kit_tab_goes_through_every_control_in_order() {
    let mut h = tab_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let order = vec![
        id("a"),
        id("b"),
        id("on"),
        choice_id(id("one"), 0),
        choice_id(id("one"), 1),
        choice_id(id("one"), 2),
        id("message"),
        id("list"),
        id("ok"),
        id("cancel"),
    ];
    assert_eq!(h.controls, order);
    focus(&mut drv, &mut h, id("a"));
    for want in &order[1..] {
        drv.key(&mut h, Key::Tab, Modifiers::NONE);
        assert_eq!(focused(&drv), Some(*want));
    }
    drv.key(&mut h, Key::Tab, Modifiers::SHIFT);
    assert_eq!(focused(&drv), Some(id("ok")));
    // Typed into each field it reaches, the text goes there alone.
    focus(&mut drv, &mut h, id("a"));
    drv.frame(&mut h, vec![Event::Text("가".into())], Modifiers::NONE);
    drv.key(&mut h, Key::Tab, Modifiers::NONE);
    drv.frame(&mut h, vec![Event::Text("나".into())], Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!((h.a.as_str(), h.b.as_str()), ("가", "나"));
}

/// Space chooses the focused choice of one of several, as Enter does where the dialog leaves
/// Enter; where the dialog takes Enter (the git panel's) it is the dialog's and chooses
/// nothing. A click chooses and takes the keyboard.
#[test]
fn x4kit_space_and_enter_choose_one_of_several() {
    let mut h = tab_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, choice_id(id("one"), 1));
    drv.key(&mut h, Key::Space, Modifiers::NONE);
    assert_eq!(h.one, Some(1));
    assert_eq!(h.take_clicked(), vec![choice_id(id("one"), 1)]);
    let l = boxed(&drv, "Tab");
    assert!(rows(&l).join("\n").contains("( ) merge  (•) rebase"));
    let rebase = place(&l, "(•) rebase");
    assert_eq!(
        pen_at(&l, rebase.x, rebase.y),
        bar_pen(),
        "the focus's colours"
    );
    let merge = place(&l, "( ) merge");
    assert_eq!(pen_at(&l, merge.x, merge.y), text_pen());
    // Enter the dialog takes: the dialog's, not the choice's.
    focus(&mut drv, &mut h, choice_id(id("one"), 2));
    drv.key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!((h.one, h.enters), (Some(1), 1));
    // Enter the dialog leaves: the focused choice's.
    h.takes_enter = false;
    drv.key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!((h.one, h.enters), (Some(2), 1));
    // A click: chosen, and the keyboard there.
    let l = boxed(&drv, "Tab");
    let merge = place(&l, "( ) merge");
    drv.click(&mut h, at_cell(merge.x + 1, merge.y));
    assert_eq!(h.one, Some(0));
    assert_eq!(focused(&drv), Some(choice_id(id("one"), 0)));
}

fn any_dialog() -> Host {
    let parts = vec![
        field("Name", "a"),
        any_of("Show", &["Tags", "Stashes", "Remotes"]),
        buttons(),
    ];
    Host::new("Any", 40, parts)
}

/// Any of several: Space turns the focused choice on or off, once a press — two presses in one
/// pass turn it twice; a Space before a Tab in one pass is the choice's that had the keyboard,
/// one after it the choice's the Tab gives it to.
#[test]
fn x4kit_space_turns_a_choice_of_any_once_a_press() {
    let mut h = any_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let tags = choice_id(id("any"), 0);
    focus(&mut drv, &mut h, tags);
    drv.key(&mut h, Key::Space, Modifiers::NONE);
    assert_eq!(&h.any[..3], [true, false, false]);
    assert!(rows(&boxed(&drv, "Any"))
        .join("\n")
        .contains("[X] Tags  [ ] Stashes"));
    let space = || down(Key::Space, Modifiers::NONE);
    drv.frame(&mut h, vec![space(), space()], Modifiers::NONE);
    assert_eq!(&h.any[..3], [true, false, false], "on and off again");
    drv.frame(&mut h, vec![space()], Modifiers::NONE);
    assert_eq!(&h.any[..3], [false, false, false]);
    // Space, then Tab: Tags turns; the keyboard goes on to Stashes.
    drv.frame(
        &mut h,
        vec![space(), down(Key::Tab, Modifiers::NONE)],
        Modifiers::NONE,
    );
    drv.idle(&mut h, 1);
    assert_eq!(&h.any[..3], [true, false, false]);
    assert_eq!(focused(&drv), Some(choice_id(id("any"), 1)));
    // Tab, then Space: the keyboard goes on to Remotes, which turns.
    drv.frame(
        &mut h,
        vec![down(Key::Tab, Modifiers::NONE), space()],
        Modifiers::NONE,
    );
    drv.idle(&mut h, 1);
    assert_eq!(focused(&drv), Some(choice_id(id("any"), 2)));
    assert_eq!(&h.any[..3], [true, false, true]);
}

/// Space as the window sends it — the key and its text in one pass — is one press, and its
/// text is taken with it: nothing behind the dialog sees it, in a pass alone or with a Tab after
/// it.
#[test]
fn x4kit_space_with_its_text_is_one_press_and_types_nothing() {
    let mut h = tab_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, choice_id(id("one"), 1));
    drv.press_typed(&mut h, Key::Space, " ");
    assert_eq!(h.one, Some(1));
    assert_eq!(std::mem::take(&mut h.left), Vec::<String>::new());
    focus(&mut drv, &mut h, choice_id(id("one"), 2));
    let pass = vec![
        down(Key::Space, Modifiers::NONE),
        Event::Text(" ".into()),
        down(Key::Tab, Modifiers::NONE),
    ];
    drv.frame(&mut h, pass, Modifiers::NONE);
    drv.idle(&mut h, 2);
    assert_eq!((h.one, focused(&drv)), (Some(2), Some(id("message"))));
    assert_eq!(std::mem::take(&mut h.left), Vec::<String>::new());
    // The list: one choice of its bar's row.
    focus(&mut drv, &mut h, id("list"));
    drv.press_typed(&mut h, Key::Space, " ");
    assert_eq!(h.chosen, vec![0]);
    assert_eq!(h.left, Vec::<String>::new());
}

/// A Space with modifiers is not a choice's: Shift+Space or Ctrl+Space on a focused choice
/// chooses nothing (the kit's keys are taken with exactly no modifiers, as `keys::take`'s
/// `Mods::None`).
#[test]
fn x4kit_a_space_with_modifiers_chooses_nothing() {
    let mut h = tab_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, choice_id(id("one"), 1));
    for mods in [Modifiers::SHIFT, Modifiers::COMMAND] {
        let pass = vec![down(Key::Space, mods), Event::Text(" ".into())];
        drv.frame(&mut h, pass, mods);
        drv.idle(&mut h, 1);
        assert_eq!(h.one, None, "{mods:?}");
    }
    drv.press_typed(&mut h, Key::Space, " ");
    assert_eq!(h.one, Some(1));
}

/// One Space in the pass a Tab leaves a field or a message field for a choice or a list acts
/// once: the field that had the keyboard read the pass and typed it, so the choice it reaches
/// neither turns nor is chosen, nor the list's row (`[Tab, Space, its text]`).
#[test]
fn x4kit_one_space_after_a_tab_from_a_field_acts_once() {
    let tab_space = || {
        vec![
            down(Key::Tab, Modifiers::NONE),
            down(Key::Space, Modifiers::NONE),
            Event::Text(" ".into()),
        ]
    };
    let mut h = any_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("a"));
    drv.frame(&mut h, tab_space(), Modifiers::NONE);
    drv.idle(&mut h, 2);
    assert_eq!(focused(&drv), Some(choice_id(id("any"), 0)));
    assert_eq!((h.a.as_str(), &h.any[..3]), (" ", &[false; 3][..]));
    // A field before a list.
    let mut h = list_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("a"));
    drv.frame(&mut h, tab_space(), Modifiers::NONE);
    drv.idle(&mut h, 2);
    assert_eq!(focused(&drv), Some(id("list")));
    assert_eq!((h.a.as_str(), h.chosen.as_slice()), (" ", &[][..]));
    // A message field before a list.
    let mut h = tab_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("message"));
    drv.frame(&mut h, tab_space(), Modifiers::NONE);
    drv.idle(&mut h, 2);
    assert_eq!(focused(&drv), Some(id("list")));
    assert_eq!((h.message.as_str(), h.chosen.as_slice()), (" ", &[][..]));
}

/// Space then Tab in one pass on check boxes given by id turns the one that had the keyboard,
/// and the keyboard goes on: neither the next box nor the next button acts.
#[test]
fn x4kit_space_then_tab_turns_the_check_box_that_had_the_keyboard() {
    let parts = vec![
        check("Sign off", "on"),
        check("한글 확인", "also"),
        buttons(),
    ];
    let mut h = Host::new("Checks", 40, parts);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("on"));
    let space_tab = || {
        vec![
            down(Key::Space, Modifiers::NONE),
            Event::Text(" ".into()),
            down(Key::Tab, Modifiers::NONE),
        ]
    };
    drv.frame(&mut h, space_tab(), Modifiers::NONE);
    drv.idle(&mut h, 2);
    assert_eq!((h.on, h.also), (true, false));
    assert_eq!(focused(&drv), Some(id("also")));
    assert_eq!(h.take_clicked(), vec![id("on")]);
    drv.frame(&mut h, space_tab(), Modifiers::NONE);
    drv.idle(&mut h, 2);
    assert_eq!((h.on, h.also), (true, true));
    assert_eq!(focused(&drv), Some(id("ok")));
    assert_eq!(h.take_clicked(), vec![id("also")], "Run is not clicked");
    // Space, Space in one pass: twice, each recorded.
    focus(&mut drv, &mut h, id("on"));
    let space = || down(Key::Space, Modifiers::NONE);
    drv.frame(&mut h, vec![space(), space()], Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!((h.on, h.also), (true, true));
    assert_eq!(h.take_clicked(), vec![id("on"), id("on")]);
    // A click still turns it.
    let l = boxed(&drv, "Checks");
    let on = place(&l, "[X] Sign off");
    drv.click(&mut h, at_cell(on.x + 1, on.y));
    assert!(!h.on, "a click turns it off");
}

// ---------------------------------------------------------------------------------------------
// The message field.

fn message_dialog(rows: u16, nominal: usize) -> Host {
    let parts = vec![
        Part::Text("Commit the staged changes.".into(), Ink::Text),
        message("Message", rows),
        buttons(),
    ];
    Host::new("Commit", nominal, parts)
}

fn shift_enter() -> Event {
    down(Key::Enter, Modifiers::SHIFT)
}

/// Shift+Enter is a new line; a plain Enter is never typed — the dialog's where it takes it,
/// nothing where it does not. Text, Shift+Enter and text in one pass are one edit each, in
/// order.
#[test]
fn x4kit_shift_enter_is_a_new_line_and_enter_is_the_dialogs() {
    let mut h = message_dialog(3, 40);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("message"));
    let typed = |t: &str| Event::Text(t.into());
    drv.frame(
        &mut h,
        vec![typed("가"), shift_enter(), typed("나")],
        Modifiers::SHIFT,
    );
    drv.idle(&mut h, 1);
    assert_eq!(h.message, "가\n나");
    assert_eq!(h.enters, 0);
    drv.key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!((h.message.as_str(), h.enters), ("가\n나", 1));
    h.takes_enter = false;
    drv.key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(h.message, "가\n나", "a plain Enter is never typed");
    drv.key(&mut h, Key::Enter, Modifiers::SHIFT);
    assert_eq!(h.message, "가\n나\n");
    // The rows in cells, the caret on the new empty row's first cell.
    let l = boxed(&drv, "Commit");
    let ga = place(&l, "가");
    let na = place(&l, "나");
    assert_eq!((na.x, na.y), (ga.x, ga.y + 1));
    assert_eq!(pen_at(&l, ga.x, ga.y), field_pen());
    assert_eq!(l.caret, Some(Position::new(ga.x, ga.y + 2)));
    same_in_a_terminal(&drv);
}

/// The text wraps by cells, its room a cell narrower than the field (the caret's cell after a
/// full row): at its last blank that fits, the blank ending the row above, else after its last
/// whole glyph — a Hangul glyph never split, on an odd room too.
#[test]
fn x4kit_the_message_wraps_by_cells() {
    // A box of 12 cells inside: an 11-cell room.
    let parts = vec![message("", 3)];
    let mut h = Host::new("M", 0, parts);
    let mut drv = Driver::new(640.0, 400.0);
    h.message = "가나다라마바사".into();
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "M");
    let first = place(&l, "가나다라마");
    let rest = place(&l, "바사");
    assert_eq!((rest.x, rest.y), (first.x, first.y + 1), "{:#?}", rows(&l));
    // Typed: broken after the blank that fits; the caret after "끝" on the third row.
    h.message.clear();
    focus(&mut drv, &mut h, id("message"));
    let typed = Event::Text("가나 다라마바사 끝".into());
    drv.frame(&mut h, vec![typed], Modifiers::NONE);
    drv.idle(&mut h, 1);
    let l = boxed(&drv, "M");
    let all = rows(&l);
    let at = place(&l, "가나");
    assert_eq!(place(&l, "다라마바사").y, at.y + 1, "{all:#?}");
    assert_eq!(place(&l, "끝").y, at.y + 2, "{all:#?}");
    assert_eq!(l.caret, Some(Position::new(at.x + 2, at.y + 2)));
    // A Hangul glyph typed at the end of a full row goes whole to the next.
    h.message.clear();
    drv.frame(
        &mut h,
        vec![Event::Text("가나다라마".into())],
        Modifiers::NONE,
    );
    drv.frame(&mut h, vec![Event::Text("바".into())], Modifiers::NONE);
    drv.idle(&mut h, 1);
    let l = boxed(&drv, "M");
    assert_eq!(place(&l, "바").y, place(&l, "가나다라마").y + 1);
    same_in_a_terminal(&drv);
}

/// Past its rows the field scrolls with the caret: the last rows typed show, ↑ ░ ↓ on the box's
/// right border; the wheel scrolls it without moving the caret (hidden while out of sight); a
/// click on a row it shows puts the caret there, one on the text above it does not; the box
/// stays as it was; the caret is the same cell in a terminal.
#[test]
fn x4kit_the_message_scrolls_with_its_caret() {
    let mut h = message_dialog(3, 40);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let (covers, modal) = (h.covers.clone(), h.modal);
    focus(&mut drv, &mut h, id("message"));
    let mut typed = vec![];
    for (k, word) in ["one", "two", "three", "four", "five", "six"]
        .iter()
        .enumerate()
    {
        if k > 0 {
            typed.push(shift_enter());
        }
        typed.push(Event::Text(word.to_string()));
    }
    drv.frame(&mut h, typed, Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!(h.message, "one\ntwo\nthree\nfour\nfive\nsix");
    assert_eq!(
        (&h.covers, h.modal),
        (&covers, modal),
        "the box keeps its size"
    );
    let l = boxed(&drv, "Commit");
    let all = rows(&l).join("\n");
    assert!(!all.contains("three") && all.contains("four"), "{all}");
    let six = place(&l, "six");
    assert_eq!(place(&l, "four").y + 2, six.y);
    assert_eq!(l.caret, Some(Position::new(six.x + 3, six.y)));
    // The scroll bar on the right border beside the field's rows, its thumb at the end.
    let border = six.x - 2 + 40 + 3;
    assert_eq!(
        (
            symbol_at(&l, border, six.y - 2),
            symbol_at(&l, border, six.y)
        ),
        ("↑".to_string(), "↓".to_string()),
        "{all}"
    );
    same_in_a_terminal(&drv);
    // A click on the dialog's text above the field, where the rows scrolled out of it would
    // stand: the caret stays at the end, the rows as they were.
    let end = h.message.chars().count();
    let caret = |drv: &Driver| {
        let state = egui::text_edit::TextEditState::load(&drv.ctx, id("message")).unwrap();
        state.cursor.char_range().unwrap().primary.index.0
    };
    let head = place(&l, "Commit the staged changes.");
    drv.click(&mut h, at_cell(head.x + 2, head.y));
    assert_eq!(caret(&drv), end);
    assert_eq!(place(&boxed(&drv, "Commit"), "six").y, six.y);
    // The wheel: up to the top; the caret out of sight, not drawn.
    focus(&mut drv, &mut h, id("message"));
    drv.wheel(&mut h, at_cell(six.x + 1, six.y), 3.0);
    let l = boxed(&drv, "Commit");
    let one = place(&l, "one");
    assert_eq!(place(&l, "three").y, one.y + 2);
    assert_eq!(l.caret, None, "{:#?}", rows(&l));
    let screen = same_in_a_terminal(&drv);
    assert_eq!(screen.caret, None);
    assert_eq!((&h.covers, h.modal), (&covers, modal));
    // A click on "two"'s row after its text: the caret there, on the second row.
    drv.click(&mut h, at_cell(one.x + 6, one.y + 1));
    assert_eq!(caret(&drv), "one\ntwo".chars().count());
    let l = boxed(&drv, "Commit");
    assert_eq!(l.caret, Some(Position::new(one.x + 3, one.y + 1)));
    same_in_a_terminal(&drv);
    // Typing there: the text where the caret is.
    drv.frame(&mut h, vec![Event::Text("!".into())], Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert!(h.message.starts_with("one\ntwo!\nthree"), "{:?}", h.message);
    assert_eq!(h.covers, covers);
}

/// A message longer than its rows opens at its top, and once it has the keyboard its caret is
/// on the first cell (egui's own field would put it at the end).
#[test]
fn x4kit_a_long_message_opens_at_its_top() {
    let mut h = message_dialog(3, 40);
    h.message = "subject\n\nline 3\nline 4\nline 5\nline 6".into();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Commit");
    let all = rows(&l).join("\n");
    assert!(all.contains("subject") && all.contains("line 3"), "{all}");
    assert!(!all.contains("line 4"), "{all}");
    focus(&mut drv, &mut h, id("message"));
    let l = boxed(&drv, "Commit");
    let subject = place(&l, "subject");
    assert_eq!(l.caret, Some(Position::new(subject.x, subject.y)));
    assert!(rows(&l).join("\n").contains("subject"));
}

/// A message field shown again after its dialog closed — the same id, another text — starts
/// afresh: at its top, unfocused; once it has the keyboard, its caret at its start.
#[test]
fn x4kit_a_message_shown_again_starts_afresh() {
    let mut h = message_dialog(3, 40);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("message"));
    let mut typed = vec![];
    for (k, word) in ["one", "two", "three", "four", "five"].iter().enumerate() {
        if k > 0 {
            typed.push(shift_enter());
        }
        typed.push(Event::Text(word.to_string()));
    }
    drv.frame(&mut h, typed, Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert!(!rows(&boxed(&drv, "Commit")).join("\n").contains("one"));
    h.hidden = true;
    drv.idle(&mut h, 2);
    h.hidden = false;
    h.message = "first\nsecond\nthird\nfourth\nfifth".into();
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Commit");
    let all = rows(&l).join("\n");
    assert!(all.contains("first") && !all.contains("fourth"), "{all}");
    assert_eq!(l.caret, None);
    focus(&mut drv, &mut h, id("message"));
    let l = boxed(&drv, "Commit");
    let first = place(&l, "first");
    assert_eq!(l.caret, Some(Position::new(first.x, first.y)));
}

/// On a window too short for the dialog, a message field's rows and a list's give way first,
/// the most first, down to what fits; the box and its shadow stay inside the window. A text shown
/// whole ([`Part::Whole`], F-lost-line) lays the box out exactly as a plain one, one row or two.
#[test]
fn x4kit_a_short_window_cuts_the_message_and_the_list_first() {
    let items: Vec<String> = (0..10).map(|k| format!("item {k}")).collect();
    let refs: Vec<(&str, &str)> = items.iter().map(|i| (i.as_str(), "")).collect();
    let parts = vec![
        Part::Text("Pick one.".into(), Ink::Text),
        message("Message", 8),
        list(&refs, 8),
        buttons(),
    ];
    for (w, h_px, want) in [(640.0, 400.0, 8), (480.0, 320.0, 6)] {
        let mut h = Host::new("Short", 40, parts.clone());
        h.message = (0..10)
            .map(|k| format!("line {k}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut drv = Driver::new(w, h_px);
        drv.idle(&mut h, 2);
        let l = boxed(&drv, "Short");
        let shown = |name: &str| {
            (0..10)
                .filter(|k| {
                    !cells::find(std::slice::from_ref(&l), &format!("{name} {k}")).is_empty()
                })
                .count()
        };
        assert_eq!(
            (shown("line"), shown("item")),
            (want, want),
            "{:#?}",
            rows(&l)
        );
        let (cols, rows_n) = size(&drv);
        for c in &h.covers {
            assert!(
                c.right() <= cols && c.bottom() <= rows_n,
                "{c:?} inside {cols}x{rows_n}"
            );
        }
        same_in_a_terminal(&drv);
        // Its text shown whole lays the box out exactly as a plain one where no text is cut: one
        // row, or two that the message and the list give way to (F-lost-line).
        let grid = dialog::grid(&drv.ctx);
        let two = "Pick one of the items in the list below, write the message above it, and then \
                   press Run to go on.";
        for (text, n) in [("Pick one.", 1), (two, 2)] {
            let with = |part: Part| {
                let mut all = parts.clone();
                all[0] = part;
                dialog::layout(grid, "Short", 40, &all)
            };
            let plain = with(Part::Text(text.into(), Ink::Text));
            let whole = with(Part::Whole(text.into(), Ink::Text));
            assert_eq!(format!("{whole:?}"), format!("{plain:?}"), "{w}x{h_px}");
            let rows = dialog::wrap(text, whole.width());
            assert_eq!(rows.len(), n, "{rows:?}");
            assert_eq!(&whole.texts()[..n], &rows[..], "{w}x{h_px}: uncut");
        }
    }
}

/// The scroll bars on the box's border beside a message field and a list take the pointer as
/// the report's does: ↓ a row, a click on the track past the thumb a page; the list's bar stays
/// where it was.
#[test]
fn x4kit_the_scroll_bars_of_a_message_and_a_list_take_clicks() {
    let items: Vec<String> = (0..10).map(|k| format!("item {k}")).collect();
    let refs: Vec<(&str, &str)> = items.iter().map(|i| (i.as_str(), "")).collect();
    let parts = vec![message("Message", 5), list(&refs, 4), buttons()];
    let mut h = Host::new("Bars", 40, parts);
    h.message = (0..10)
        .map(|k| format!("line {k}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Bars");
    let top = place(&l, "line 0");
    let border = top.x + 40 + 1;
    assert_eq!(symbol_at(&l, border, top.y + 4), "↓");
    drv.click(&mut h, at_cell(border, top.y + 4));
    let l = boxed(&drv, "Bars");
    assert!(cells::find(std::slice::from_ref(&l), "line 0").is_empty());
    assert_eq!(place(&l, "line 1").y, top.y);
    // The track's last cell, past the thumb: a page (five rows), to the end.
    drv.click(&mut h, at_cell(border, top.y + 3));
    let l = boxed(&drv, "Bars");
    assert_eq!(place(&l, "line 5").y, top.y, "{:#?}", rows(&l));
    // The list: ↓ on its bar scrolls its rows, not its bar.
    let item0 = place(&l, "item 0");
    assert_eq!(symbol_at(&l, border, item0.y + 3), "↓");
    drv.click(&mut h, at_cell(border, item0.y + 3));
    assert_eq!((h.bar.at, h.bar.top), (0, 1));
    let l = boxed(&drv, "Bars");
    assert_eq!(place(&l, "item 1").y, item0.y);
    same_in_a_terminal(&drv);
}

/// A check box `by_id` does not name, after the first (which `Inputs::check` holds), keeps
/// egui's click: Space on it is not taken out of the pass, and egui clicks it once.
#[test]
fn x4kit_an_unnamed_second_check_box_keeps_egui_s_click() {
    let parts = vec![check("Sign off", "on"), check("Spare", "spare"), buttons()];
    let mut h = Host::new("Checks", 40, parts);
    h.legacy = true;
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("spare"));
    let space = || down(Key::Space, Modifiers::NONE);
    drv.frame(&mut h, vec![space(), space()], Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!(h.spare_clicks, 1, "egui's click, once a pass");
    assert_eq!(
        h.left_keys,
        vec![Key::Space, Key::Space],
        "left in the pass"
    );
    assert!(!h.on);
}

/// A selection in a message field — over every row (Ctrl/⌘+A), or a part of one row (Shift+→)
/// — shows in the bar's colours where it is, and the field goes on editing: typing replaces it.
#[test]
fn x4kit_a_selection_over_rows_of_a_message_shows_and_types_over() {
    let mut h = message_dialog(3, 40);
    h.message = "one\ntwo\nthree".into();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("message"));
    drv.key(&mut h, Key::A, Modifiers::COMMAND);
    let l = boxed(&drv, "Commit");
    for word in ["one", "two", "three"] {
        let at = place(&l, word);
        assert_eq!(pen_at(&l, at.x, at.y), bar_pen(), "{word}");
    }
    same_in_a_terminal(&drv);
    // Cmd/Ctrl+↑: the text's start (egui's Home is the row's).
    drv.key(&mut h, Key::ArrowUp, Modifiers::COMMAND);
    for _ in 0..2 {
        drv.key(&mut h, Key::ArrowRight, Modifiers::SHIFT);
    }
    let l = boxed(&drv, "Commit");
    let one = place(&l, "one");
    assert_eq!(pen_at(&l, one.x + 1, one.y), bar_pen());
    assert_eq!(pen_at(&l, one.x + 2, one.y), field_pen());
    drv.frame(&mut h, vec![Event::Text("새".into())], Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!(h.message, "새e\ntwo\nthree");
}

/// A message of 200 KB on one line in a narrow field of three rows: a pass without input cuts
/// only the rows it shows and lays no glyph; a typed character lays the text once again, in
/// work linear in its length; the rows it shows follow the caret to the end.
#[test]
fn x4kit_a_long_message_costs_its_rows_not_its_length_a_pass() {
    let mut h = Host::new("Long", 16, vec![message("", 3)]);
    h.message = "word ".repeat(40_960);
    let len = h.message.len();
    let mut drv = Driver::new(640.0, 400.0);
    for _ in 0..2 {
        work::take();
        work::budget(Some(3 * len));
        drv.idle(&mut h, 1);
    }
    let idle = |drv: &mut Driver, h: &mut Host| {
        work::take();
        work::budget(Some(200));
        drv.idle(h, 1);
        let done = work::take();
        assert_eq!(done.glyphs, 0, "{done:?}");
        assert!(done.cut <= 3 * 16, "{done:?}");
    };
    idle(&mut drv, &mut h);
    focus(&mut drv, &mut h, id("message"));
    idle(&mut drv, &mut h);
    work::take();
    work::budget(None);
    drv.key(&mut h, Key::ArrowDown, Modifiers::COMMAND);
    work::take();
    work::budget(Some(3 * len));
    drv.frame(&mut h, vec![Event::Text("!".into())], Modifiers::NONE);
    let done = work::take();
    assert!(done.glyphs <= 2 * len && done.cut <= 3 * len, "{done:?}");
    idle(&mut drv, &mut h);
    work::budget(None);
    assert!(h.message.ends_with("word !"));
    let l = boxed(&drv, "Long");
    assert!(rows(&l).join("\n").contains("word !"), "{:#?}", rows(&l));
}

/// The wheel over a message field scrolls its rows and leaves a report's rows that scroll in
/// the same dialog where they were; over the report's rows it scrolls those.
#[test]
fn x4kit_the_wheel_over_a_message_leaves_the_reports_rows() {
    let report: Vec<(String, Ink)> = (0..30).map(|k| (format!("step {k}"), Ink::Text)).collect();
    let parts = vec![
        Part::Wrapped {
            rows: Wrapped::new(report),
            most: 4,
            top: 0,
        },
        message("Message", 3),
        buttons(),
    ];
    let mut h = Host::new("Report", 40, parts);
    h.message = (0..10)
        .map(|k| format!("line {k}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Report");
    let line0 = place(&l, "line 0");
    drv.wheel(&mut h, at_cell(line0.x + 2, line0.y), -1.0);
    assert_eq!(h.report_top, 0, "the report's rows stay");
    let l = boxed(&drv, "Report");
    assert_eq!(
        place(&l, "line 3").y,
        line0.y,
        "the message's rows scrolled"
    );
    let step0 = place(&l, "step 0");
    drv.wheel(&mut h, at_cell(step0.x + 2, step0.y), -1.0);
    assert_eq!(h.report_top, 3);
    assert_eq!(place(&boxed(&drv, "Report"), "line 3").y, line0.y);
}

/// Two texts of one length, one after the other in the same field at the same room, are each
/// cut as they are: the field keeps the rows of the text it laid, and knows them by that text,
/// byte for byte — the second's rows are its own, its words where they wrap and no row cut
/// inside a character (a key of hash and length alone would hand the first text's rows on).
#[test]
fn x4kit_a_text_of_the_same_length_is_cut_anew() {
    let mut h = Host::new("M", 0, vec![message("", 3)]);
    let mut drv = Driver::new(640.0, 400.0);
    let shown = |drv: &Driver| -> Vec<String> {
        let l = boxed(drv, "M");
        let a = l.buf.area;
        (a.y + 2..a.y + 5)
            .map(|y| row(&l, y).trim_matches(['║', ' ']).to_string())
            .collect()
    };
    h.message = "aaaaa bbbbb cc".into();
    drv.idle(&mut h, 2);
    assert_eq!(shown(&drv), ["aaaaa bbbbb", "cc", ""]);
    h.message = "cc bbbbb aaaaa".into();
    drv.idle(&mut h, 1);
    assert_eq!(shown(&drv), ["cc bbbbb", "aaaaa", ""]);
    // The first text's break would fall inside the second's 가.
    h.message = "aaaaa bbbbb 가".into();
    drv.idle(&mut h, 1);
    h.message = "aaaaaaaaaa 가b".into();
    drv.idle(&mut h, 1);
    assert_eq!(shown(&drv), ["aaaaaaaaaa", "가b", ""]);
    focus(&mut drv, &mut h, id("message"));
    drv.frame(&mut h, vec![Event::Text("!".into())], Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!(h.message, "!aaaaaaaaaa 가b");
    same_in_a_terminal(&drv);
}

/// A run of 200 KB of blanks in a narrow field hangs on one row: a pass without input draws the
/// cells the field has, not the run, and reads the text only to know its rows are still its
/// own (a few times a pass, byte for byte).
#[test]
fn x4kit_a_long_run_of_blanks_costs_the_field_not_the_run_a_pass() {
    let mut h = Host::new("Blanks", 16, vec![message("", 3)]);
    h.message = format!("start{}end", " ".repeat(204_800));
    let len = h.message.len();
    let mut drv = Driver::new(640.0, 400.0);
    for _ in 0..2 {
        work::take();
        work::budget(Some(4 * len));
        drv.idle(&mut h, 1);
    }
    focus(&mut drv, &mut h, id("message"));
    for _ in 0..2 {
        work::take();
        work::budget(Some(3 * len));
        drv.idle(&mut h, 1);
        let done = work::take();
        work::budget(None);
        assert_eq!(done.glyphs, 0, "{done:?}");
        assert!(done.cut <= 3 * 16, "{done:?}");
        assert!(done.checked <= 3 * len, "{done:?}");
    }
    let l = boxed(&drv, "Blanks");
    let all = rows(&l).join("\n");
    assert!(all.contains("start") && all.contains("end"), "{all}");
    assert_eq!(place(&l, "end").y, place(&l, "start").y + 1);
}

/// The field narrowed under a still caret (the window made narrower): its text wraps again, and
/// the rows it shows follow the caret's row, which moved down.
#[test]
fn x4kit_a_narrower_field_keeps_its_caret_in_view() {
    let mut h = Host::new("Narrow", 60, vec![message("", 3)]);
    h.message = "word ".repeat(60).trim_end().to_string();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("message"));
    drv.key(&mut h, Key::ArrowDown, Modifiers::COMMAND);
    let caret = |drv: &Driver| boxed(drv, "Narrow").caret;
    let wide = caret(&drv).expect("the caret in view");
    drv.resize(400.0, 400.0);
    drv.idle(&mut h, 2);
    let narrow = caret(&drv).expect("the caret still in view");
    assert_ne!(narrow, wide, "the rows wrapped again");
    let l = boxed(&drv, "Narrow");
    let state = egui::text_edit::TextEditState::load(&drv.ctx, id("message")).unwrap();
    let at = state.cursor.char_range().unwrap().primary.index.0;
    assert_eq!(at, h.message.chars().count(), "the caret did not move");
    assert_eq!(
        symbol_at(&l, narrow.x - 4, narrow.y),
        "w",
        "{:#?}",
        rows(&l)
    );
    same_in_a_terminal(&drv);
}

// ---------------------------------------------------------------------------------------------
// The list.

fn list_dialog() -> Host {
    let names: Vec<(String, String)> = (0..10)
        .map(|k| {
            let label = if k == 3 {
                "한글 셋".to_string()
            } else {
                format!("row {k}")
            };
            let key = if k % 3 == 2 {
                String::new()
            } else {
                format!("F{k}")
            };
            (label, key)
        })
        .collect();
    let refs: Vec<(&str, &str)> = names
        .iter()
        .map(|(l, k)| (l.as_str(), k.as_str()))
        .collect();
    let parts = vec![field("Find", "a"), list(&refs, 4), buttons()];
    Host::new("Menu", 40, parts)
}

/// What the list shows: its rows' labels, top to bottom.
fn list_rows(drv: &Driver) -> Vec<String> {
    let l = boxed(drv, "Menu");
    (0..10)
        .map(|k| match k {
            3 => "한글 셋".to_string(),
            k => format!("row {k}"),
        })
        .filter(|name| !cells::find(std::slice::from_ref(&l), name).is_empty())
        .collect()
}

/// ↑ ↓ PgUp PgDn Home End move the bar while the list has the keyboard, a page its rows less
/// one; the rows it shows follow the bar; its keys stand at the right; two ↓ in one pass are
/// two rows.
#[test]
fn x4kit_the_lists_keys_move_its_bar_and_it_scrolls_with_it() {
    let mut h = list_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    assert_eq!(list_rows(&drv), ["row 0", "row 1", "row 2", "한글 셋"]);
    focus(&mut drv, &mut h, id("list"));
    let step = |drv: &mut Driver, h: &mut Host, key: Key| {
        drv.key(h, key, Modifiers::NONE);
        (h.bar.at, h.bar.top)
    };
    assert_eq!(step(&mut drv, &mut h, Key::ArrowDown), (1, 0));
    assert_eq!(step(&mut drv, &mut h, Key::ArrowDown), (2, 0));
    assert_eq!(step(&mut drv, &mut h, Key::ArrowDown), (3, 0));
    assert_eq!(step(&mut drv, &mut h, Key::ArrowDown), (4, 1));
    assert_eq!(list_rows(&drv), ["row 1", "row 2", "한글 셋", "row 4"]);
    assert_eq!(step(&mut drv, &mut h, Key::PageDown), (7, 4));
    assert_eq!(step(&mut drv, &mut h, Key::PageDown), (9, 6));
    assert_eq!(list_rows(&drv), ["row 6", "row 7", "row 8", "row 9"]);
    assert_eq!(step(&mut drv, &mut h, Key::PageUp), (6, 6));
    assert_eq!(step(&mut drv, &mut h, Key::ArrowUp), (5, 5));
    assert_eq!(step(&mut drv, &mut h, Key::Home), (0, 0));
    assert_eq!(step(&mut drv, &mut h, Key::End), (9, 6));
    assert_eq!(step(&mut drv, &mut h, Key::Home), (0, 0));
    assert_eq!(
        focused(&drv),
        Some(id("list")),
        "the keys never moved the keyboard"
    );
    // Two ↓ in one pass.
    let arrow = || down(Key::ArrowDown, Modifiers::NONE);
    drv.frame(&mut h, vec![arrow(), arrow()], Modifiers::NONE);
    assert_eq!(h.bar.at, 2);
    drv.idle(&mut h, 1);
    // The bar's row in the bar's colours across the list, its key at the right.
    let l = boxed(&drv, "Menu");
    let r1 = place(&l, "row 1");
    let r2 = place(&l, "row 2");
    assert_eq!(pen_at(&l, r2.x, r2.y), bar_pen());
    assert_eq!(pen_at(&l, r2.x + 20, r2.y), bar_pen());
    assert_eq!(pen_at(&l, r1.x, r1.y), text_pen());
    let f1 = place(&l, "F1");
    assert_eq!((f1.y, f1.right()), (r1.y, r1.x - 1 + 40 - 1));
    assert!(
        cells::find(std::slice::from_ref(&l), "F2").is_empty(),
        "row 2 has no key"
    );
    // The scroll bar on the border beside the list's rows.
    let border = r1.x - 3 + 40 + 3;
    let edge = |y: u16| symbol_at(&l, border, y);
    assert_eq!((edge(r1.y - 1), edge(r1.y + 2)), ("↑".into(), "↓".into()));
    same_in_a_terminal(&drv);
}

/// Space or Enter chooses the bar's row: in one pass with ↓, the one the bar was on at its
/// press. A click on a row chooses it and moves the bar there. The wheel scrolls the rows and
/// leaves the bar.
#[test]
fn x4kit_the_list_chooses_its_bars_row() {
    let mut h = list_dialog();
    h.takes_enter = false;
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("list"));
    let key = |k: Key| down(k, Modifiers::NONE);
    drv.frame(
        &mut h,
        vec![key(Key::ArrowDown), key(Key::Space)],
        Modifiers::NONE,
    );
    assert_eq!((std::mem::take(&mut h.chosen), h.bar.at), (vec![1], 1));
    drv.frame(
        &mut h,
        vec![key(Key::Space), key(Key::ArrowDown)],
        Modifiers::NONE,
    );
    assert_eq!((std::mem::take(&mut h.chosen), h.bar.at), (vec![1], 2));
    drv.frame(&mut h, vec![key(Key::Enter)], Modifiers::NONE);
    assert_eq!(
        std::mem::take(&mut h.chosen),
        vec![2],
        "Enter once is one choice"
    );
    drv.idle(&mut h, 1);
    assert!(h.take_clicked().contains(&id("list")));
    let l = boxed(&drv, "Menu");
    let three = place(&l, "한글 셋");
    drv.click(&mut h, at_cell(three.x + 12, three.y));
    assert_eq!((std::mem::take(&mut h.chosen), h.bar.at), (vec![3], 3));
    drv.wheel(&mut h, at_cell(three.x, three.y), -1.0);
    assert_eq!((h.bar.at, h.bar.top), (3, 3), "{:?}", list_rows(&drv));
    assert_eq!(list_rows(&drv), ["한글 셋", "row 4", "row 5", "row 6"]);
    assert!(h.chosen.is_empty());
}

/// ↓ in the first pass after Tab gave the list the keyboard moves its bar and keeps the
/// keyboard there, though egui read that ↓ as a move of the focus before the list could say it
/// keeps its arrows.
#[test]
fn x4kit_the_lists_first_arrow_after_tab_is_its_own() {
    let mut h = list_dialog();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("a"));
    drv.frame(
        &mut h,
        vec![down(Key::Tab, Modifiers::NONE)],
        Modifiers::NONE,
    );
    assert_eq!(focused(&drv), Some(id("list")));
    drv.frame(
        &mut h,
        vec![down(Key::ArrowDown, Modifiers::NONE)],
        Modifiers::NONE,
    );
    drv.idle(&mut h, 2);
    assert_eq!((focused(&drv), h.bar.at), (Some(id("list")), 1));
}

/// A list of 20,000 rows (the branch chooser's): a pass without input, and one that moves the
/// bar, measures none of its rows and draws only the rows it shows; its part is the same rows,
/// shared, pass after pass: no pass keeps them, and `Rows` is not `Clone`.
#[test]
fn x4kit_a_long_list_costs_its_view_not_its_length_a_pass() {
    let names: Vec<String> = (0..20_000).map(|k| format!("branch-{k}")).collect();
    let refs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "")).collect();
    let mut h = Host::new("Branches", 40, vec![list(&refs, 8), buttons()]);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("list"));
    let pass = |drv: &mut Driver, h: &mut Host, events: Vec<Event>| {
        work::take();
        work::budget(Some(100));
        drv.frame(h, events, Modifiers::NONE);
        let done = work::take();
        work::budget(None);
        assert_eq!(done.measured, 0, "{done:?}");
        assert!(done.drawn <= 8, "{done:?}");
    };
    pass(&mut drv, &mut h, vec![]);
    pass(&mut drv, &mut h, vec![down(Key::End, Modifiers::NONE)]);
    assert_eq!((h.bar.at, h.bar.top), (19_999, 19_992));
    let l = boxed(&drv, "Branches");
    assert!(rows(&l).join("\n").contains("branch-19999"));
    let Part::List { rows: shared, .. } = &h.parts[0] else {
        unreachable!()
    };
    assert_eq!(Arc::strong_count(shared), 1, "no pass keeps a copy");
}

// ---------------------------------------------------------------------------------------------
// Several fields and check boxes.

/// Two check boxes, each its own: a click turns the one clicked. The first field and check box
/// still take `Inputs::field` and `check` when the dialog gives them so (the list's dialogs),
/// a second field its text by its id.
#[test]
fn x4kit_several_fields_and_check_boxes_each_hold_their_own() {
    let parts = vec![
        field("Name", "a"),
        field("Email", "b"),
        check("Sign off", "on"),
        check("한글 확인", "also"),
        buttons(),
    ];
    for legacy in [false, true] {
        let mut h = Host::new("Fields", 40, parts.clone());
        h.legacy = legacy;
        let mut drv = Driver::new(640.0, 400.0);
        drv.idle(&mut h, 2);
        let l = boxed(&drv, "Fields");
        let also = place(&l, "[ ] 한글 확인");
        drv.click(&mut h, at_cell(also.x + 1, also.y));
        assert_eq!((h.on, h.also), (false, true), "legacy {legacy}");
        let on = place(&l, "[ ] Sign off");
        drv.click(&mut h, at_cell(on.x + 1, on.y));
        assert_eq!((h.on, h.also), (true, true), "legacy {legacy}");
        assert!(rows(&boxed(&drv, "Fields"))
            .join("\n")
            .contains("[X] 한글 확인"));
        focus(&mut drv, &mut h, id("a"));
        drv.frame(&mut h, vec![Event::Text("홍".into())], Modifiers::NONE);
        focus(&mut drv, &mut h, id("b"));
        drv.frame(&mut h, vec![Event::Text("z@".into())], Modifiers::NONE);
        drv.idle(&mut h, 1);
        assert_eq!(
            (h.a.as_str(), h.b.as_str()),
            ("홍", "z@"),
            "legacy {legacy}"
        );
        let l = boxed(&drv, "Fields");
        let b = place(&l, "z@");
        assert_eq!(pen_at(&l, b.x, b.y), field_pen());
        assert_eq!(
            l.caret,
            Some(Position::new(b.x + 2, b.y)),
            "the focused field's caret"
        );
        same_in_a_terminal(&drv);
    }
}

// ---------------------------------------------------------------------------------------------
// F-restore-scroll: choices that outgrow the grid scroll.

/// Move branch's row of one of several over 120 branches, `branch-000` …: four a row at 80
/// columns, 30 rows — more than an 80×25 grid holds — between a field and the buttons.
fn branches() -> Host {
    branches_of(120)
}

/// [`branches`] over `n` branches.
fn branches_of(n: usize) -> Host {
    let names: Vec<String> = (0..n).map(|k| format!("branch-{k:03}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let parts = vec![field("Name", "a"), one_of("Branch", &names), buttons()];
    Host::new("Move", 40, parts)
}

/// The box stands whole on its grid, its shadow's row too.
fn stands_whole(h: &Host, l: &Layer) {
    let all = rows(l);
    assert!(
        all.first().is_some_and(|r| r.contains('╔')) && all.iter().any(|r| r.contains('╚')),
        "{all:#?}"
    );
    assert!(!h.covers[2].is_empty(), "its shadow's row: {:?}", h.covers);
}

/// The choice `k` of the branches' row, as drawn: whether it shows and in the focus's colours.
fn branch_shown(drv: &Driver, k: usize) -> Option<bool> {
    let l = boxed(drv, "Move");
    let hits = cells::find(std::slice::from_ref(&l), &format!("branch-{k:03}"));
    let at = hits.first()?.cells;
    Some(pen_at(&l, at.x - 4, at.y) == bar_pen())
}

/// F-restore-scroll: a row of choices taller than the grid gives way. The box stands whole, the
/// field and the buttons on screen, the choices scrolling in their part, a scroll bar beside
/// them on the box's right border. ↓ moves the keyboard to the choice under it — one row a press,
/// two presses two rows — the rows following it; Space chooses the one it is on.
#[test]
fn x4kit_a_row_of_choices_taller_than_the_grid_scrolls() {
    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Move");
    stands_whole(&h, &l);
    let all = rows(&l).join("\n");
    for text in ["Name", "Branch ( ) branch-000", "[ Run ]", "[ Cancel ]"] {
        assert!(all.contains(text), "{text:?} not in the dialog:\n{all}");
    }
    assert!(!all.contains("branch-119"), "{all}");
    let first = place(&l, "( ) branch-000");
    let border = h.covers[0].right() - 1;
    assert_eq!(
        symbol_at(&l, border, first.y),
        "↑",
        "the choices' scroll bar"
    );
    focus(&mut drv, &mut h, choice_id(id("one"), 0));
    drv.key(&mut h, Key::ArrowDown, Modifiers::NONE);
    assert_eq!(
        focused(&drv),
        Some(choice_id(id("one"), 4)),
        "the one under it"
    );
    drv.key(&mut h, Key::ArrowDown, Modifiers::NONE);
    drv.key(&mut h, Key::ArrowDown, Modifiers::NONE);
    assert_eq!(
        focused(&drv),
        Some(choice_id(id("one"), 12)),
        "two presses, two rows"
    );
    drv.key(&mut h, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(focused(&drv), Some(choice_id(id("one"), 8)));
    for _ in 0..27 {
        drv.key(&mut h, Key::ArrowDown, Modifiers::NONE);
    }
    assert_eq!(focused(&drv), Some(choice_id(id("one"), 116)));
    assert_eq!(branch_shown(&drv, 116), Some(true), "the rows followed it");
    assert_eq!(branch_shown(&drv, 0), None, "scrolled out");
    drv.key(&mut h, Key::Space, Modifiers::NONE);
    assert_eq!(h.one, Some(116));
    let l = boxed(&drv, "Move");
    assert!(rows(&l).join("\n").contains("(•) branch-116"));
    stands_whole(&h, &l);
    same_in_a_terminal(&drv);
}

/// The wheel over the choices scrolls them, three rows a notch; the scroll bar's ↓ a row. A
/// click chooses the choice drawn under it; one where a choice was before the scroll, now on the
/// field's row above, chooses nothing.
#[test]
fn x4kit_the_wheel_and_the_scroll_bar_scroll_choices() {
    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Move");
    let first = place(&l, "( ) branch-000");
    drv.wheel(&mut h, at_cell(first.x + 2, first.y + 2), -1.0);
    let l = boxed(&drv, "Move");
    assert_eq!(place(&l, "( ) branch-012").y, first.y, "{:#?}", rows(&l));
    assert_eq!(branch_shown(&drv, 11), None);
    let border = h.covers[0].right() - 1;
    let foot = (first.y..h.covers[0].bottom())
        .find(|&y| symbol_at(&l, border, y) == "↓")
        .expect("the choices' ↓");
    drv.click(&mut h, at_cell(border, foot));
    let l = boxed(&drv, "Move");
    assert_eq!(place(&l, "( ) branch-016").y, first.y, "{:#?}", rows(&l));
    drv.click(&mut h, at_cell(first.x + 2, first.y - 1));
    assert_eq!(h.one, None, "nothing chosen above the choices");
    let at = place(&l, "( ) branch-017");
    drv.click(&mut h, at_cell(at.x + 1, at.y));
    assert_eq!(h.one, Some(17));
    assert_eq!(focused(&drv), Some(choice_id(id("one"), 17)));
    same_in_a_terminal(&drv);
}

/// The choice with the keyboard is always one drawn. Wheeled out of the rows, the keyboard goes
/// to the nearest that shows, so Space chooses that one, never one undrawn; ↑ from `[ Run ]` and
/// Shift+Tab from it land on a choice the next pass draws. A Tab and a Space in one pass from the
/// last choice drawn give the keyboard to the next, which the pass before did not draw: the Space
/// chooses nothing, the rows then show it, and the next Space chooses it.
#[test]
fn x4kit_the_keyboard_s_choice_is_always_drawn() {
    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let first = place(&boxed(&drv, "Move"), "( ) branch-000");
    focus(&mut drv, &mut h, choice_id(id("one"), 1));
    drv.wheel(&mut h, at_cell(first.x + 2, first.y + 2), -1.0);
    assert_eq!(
        focused(&drv),
        Some(choice_id(id("one"), 13)),
        "the nearest drawn"
    );
    drv.key(&mut h, Key::Space, Modifiers::NONE);
    assert_eq!(h.one, Some(13));
    assert_eq!(branch_shown(&drv, 13), Some(true));

    for (key, mods) in [
        (Key::ArrowUp, Modifiers::NONE),
        (Key::Tab, Modifiers::SHIFT),
    ] {
        focus(&mut drv, &mut h, id("ok"));
        drv.key(&mut h, key, mods);
        let Some(k) = (0..120).find(|&k| focused(&drv) == Some(choice_id(id("one"), k))) else {
            panic!("{key:?}: the keyboard on {:?}", focused(&drv));
        };
        assert_eq!(branch_shown(&drv, k), Some(true), "{key:?}: {k} drawn");
    }
    assert_eq!(
        focused(&drv),
        Some(choice_id(id("one"), 119)),
        "Shift+Tab: the last"
    );

    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let last = (0..120)
        .take_while(|&k| branch_shown(&drv, k).is_some())
        .last()
        .expect("some drawn");
    focus(&mut drv, &mut h, choice_id(id("one"), last));
    let events = vec![
        down(Key::Tab, Modifiers::NONE),
        down(Key::Space, Modifiers::NONE),
        Event::Text(" ".into()),
    ];
    drv.frame(&mut h, events, Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!(focused(&drv), Some(choice_id(id("one"), last + 1)));
    assert_eq!(h.one, None, "undrawn when the Space came");
    assert_eq!(branch_shown(&drv, last + 1), Some(true));
    drv.key(&mut h, Key::Space, Modifiers::NONE);
    assert_eq!(h.one, Some(last + 1));
}

/// A run of 70,000 rows of choices — a `files` restore of 70,000 paths — lays out and scrolls to
/// its last row: the rows' places are counted past a cell's `u16` without overflowing, the box
/// stands whole, and the wheel takes the rows to the last, drawn at their foot. A pass costs the
/// rows it shows: what it draws and the controls it makes are bounded by them, at the top and at
/// the end alike.
#[test]
fn x4kit_a_run_of_70000_rows_lays_out_and_scrolls_to_its_end() {
    let parts: Vec<Part> = (0..70_000)
        .map(|k| Part::Choices {
            label: String::new(),
            id: egui::Id::unique(("sopen-x4kit-row", k)),
            choices: vec![format!("p{k:05}")],
            many: true,
        })
        .chain([buttons()])
        .collect();
    let mut h = Host::new("Huge", 40, parts);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Huge");
    stands_whole(&h, &l);
    // 25 rows: at most that many rows drawn and choices made controls, and four more (the first,
    // the last, the one before and after), a pass.
    let idle = |drv: &mut Driver, h: &mut Host| {
        work::take();
        work::budget(Some(25 + 4));
        drv.idle(h, 1);
        work::budget(None);
        let done = work::take();
        assert!(done.drawn > 0 && done.controls > 0, "{done:?}");
    };
    idle(&mut drv, &mut h);
    let first = place(&l, "[ ] p00000");
    drv.wheel(&mut h, at_cell(first.x + 2, first.y), -30_000.0);
    idle(&mut drv, &mut h);
    let l = boxed(&drv, "Huge");
    let all = rows(&l);
    let last = (all.iter()).position(|r| r.contains("[ ] p69999"));
    let foot = (all.iter()).position(|r| r.contains("[ Run ]"));
    assert!(
        last.zip(foot).is_some_and(|(last, foot)| last < foot),
        "{all:#?}"
    );
    stands_whole(&h, &l);
}

/// A wheel notch over `at`'s run, in one frame: `lines` down (negative) or up.
fn wheel_frame(drv: &mut Driver, h: &mut Host, lines: f32) {
    let notch = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0.0, lines),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    drv.frame(h, vec![notch], Modifiers::NONE);
}

/// Review round 1 (F1): a click in the pass right after the rows moved chooses the choice the
/// screen shows under the pointer — never the one egui's rects of the pass before had there.
#[test]
fn x4kit_a_click_right_after_the_rows_moved_chooses_what_shows_under_it() {
    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let first = place(&boxed(&drv, "Move"), "( ) branch-000");
    drv.move_to(&mut h, at_cell(first.x + 1, first.y));
    wheel_frame(&mut drv, &mut h, -1.0);
    // What the screen shows under the pointer, as the press comes.
    let l = boxed(&drv, "Move");
    let row = row(&l, first.y);
    let under = (0..120)
        .find(|k| {
            let at = cells::find(std::slice::from_ref(&l), &format!("( ) branch-{k:03}"));
            at.first()
                .is_some_and(|hit| hit.cells.y == first.y && hit.cells.x == first.x)
        })
        .unwrap_or_else(|| panic!("no choice under the pointer: {row:?}"));
    assert_ne!(under, 0, "the rows moved: {row:?}");
    drv.press(&mut h, egui::PointerButton::Primary);
    drv.release(&mut h, egui::PointerButton::Primary);
    drv.idle(&mut h, 1);
    assert_eq!(h.one, Some(under), "{row:?}");
    assert_eq!(focused(&drv), Some(choice_id(id("one"), under)));
}

/// Review round 1 (L1): at a run's first and last rows ↑ and ↓ leave it as egui moves the
/// keyboard — ↑ from the first row to the field above, ↓ from the last row to the buttons.
#[test]
fn x4kit_arrows_at_a_run_s_edges_leave_it() {
    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, choice_id(id("one"), 0));
    drv.key(&mut h, Key::ArrowUp, Modifiers::NONE);
    assert_eq!(focused(&drv), Some(id("a")), "↑ to the field");
    focus(&mut drv, &mut h, choice_id(id("one"), 116));
    assert_eq!(branch_shown(&drv, 116), Some(true));
    drv.key(&mut h, Key::ArrowDown, Modifiers::NONE);
    let now = focused(&drv);
    assert!(
        now == Some(id("ok")) || now == Some(id("cancel")),
        "↓ to the buttons: {now:?}"
    );
}

/// Review round 1 (L2): a text in the error colour after a run of choices — a quick edit's
/// failing check — ends the run: it stays on screen however the rows scroll.
#[test]
fn x4kit_an_error_after_a_run_of_choices_never_scrolls_away() {
    let names: Vec<String> = (0..120).map(|k| format!("branch-{k:03}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let why = "the branch is checked out elsewhere";
    let parts = vec![
        field("Name", "a"),
        one_of("Branch", &names),
        Part::Text(why.to_string(), Ink::Error),
        buttons(),
    ];
    let mut h = Host::new("Move", 40, parts);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Move");
    stands_whole(&h, &l);
    let first = place(&l, "( ) branch-000");
    let at = place(&l, why);
    assert!(at.y > first.y, "{:#?}", rows(&l));
    drv.wheel(&mut h, at_cell(first.x + 2, first.y), -100.0);
    let l = boxed(&drv, "Move");
    assert!(branch_shown(&drv, 119).is_some(), "{:#?}", rows(&l));
    assert_eq!(place(&l, why).y, at.y, "{:#?}", rows(&l));
}

/// Fix-check (Claude 1): ↓ from the second choice of the last row shown gives the keyboard to the
/// choice under it, below the rows shown — and in that very pass it is one of the dialog's
/// controls, so a dialog that keeps the keyboard among its controls (the filters) never takes it
/// back for its field.
#[test]
fn x4kit_the_choice_an_arrow_gives_the_keyboard_to_is_a_control_that_pass() {
    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let last = (0..120)
        .rev()
        .find(|&k| k % 4 == 1 && branch_shown(&drv, k).is_some())
        .expect("a second choice shown");
    focus(&mut drv, &mut h, choice_id(id("one"), last));
    drv.frame(
        &mut h,
        vec![down(Key::ArrowDown, Modifiers::NONE)],
        Modifiers::NONE,
    );
    let now = choice_id(id("one"), last + 4);
    assert_eq!(focused(&drv), Some(now));
    assert!(h.controls.contains(&now), "{:?}", h.controls);
    drv.idle(&mut h, 1);
    assert_eq!(focused(&drv), Some(now));
}

/// Fix-check (Claude 1): the choice the keyboard goes to when the wheel scrolls its own away —
/// thirty rows down, past every row the pass before showed — is one of the controls of that pass.
#[test]
fn x4kit_the_choice_the_wheel_gives_the_keyboard_to_is_a_control_that_pass() {
    let mut h = branches_of(400);
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let first = place(&boxed(&drv, "Move"), "( ) branch-000");
    focus(&mut drv, &mut h, choice_id(id("one"), 1));
    drv.move_to(&mut h, at_cell(first.x + 2, first.y + 2));
    wheel_frame(&mut drv, &mut h, -10.0);
    let now = focused(&drv).expect("a choice has the keyboard");
    assert_ne!(now, choice_id(id("one"), 1));
    assert!(h.controls.contains(&now), "{now:?} not in {:?}", h.controls);
}

/// Review L-b: a click acts only where its press and its release are on the same choice — the
/// rows scrolled under a held button, the release on another choice, choose nothing.
#[test]
fn x4kit_a_press_and_a_release_on_two_choices_choose_nothing() {
    let mut h = branches();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let first = place(&boxed(&drv, "Move"), "( ) branch-000");
    drv.move_to(&mut h, at_cell(first.x + 1, first.y));
    drv.press(&mut h, egui::PointerButton::Primary);
    wheel_frame(&mut drv, &mut h, -1.0);
    drv.release(&mut h, egui::PointerButton::Primary);
    drv.idle(&mut h, 1);
    assert_eq!(h.one, None);
}

/// Review L-a: a choice's place among the run's, kept between passes, is checked against its id:
/// a row taken out above the one with the keyboard leaves the keyboard on that same row's choice.
#[test]
fn x4kit_the_keyboard_s_choice_is_found_by_its_id_when_rows_go() {
    let row = |k: usize| egui::Id::unique(("sopen-x4kit-entry", k));
    let parts = |without: Option<usize>| -> Vec<Part> {
        (0..40)
            .filter(|k| Some(*k) != without)
            .map(|k| Part::Choices {
                label: String::new(),
                id: row(k),
                choices: vec![format!("entry {k:02}")],
                many: true,
            })
            .chain([buttons()])
            .collect()
    };
    let mut h = Host::new("Entries", 40, parts(None));
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let ten = choice_id(row(10), 0);
    focus(&mut drv, &mut h, ten);
    h.parts = parts(Some(3));
    drv.idle(&mut h, 3);
    assert_eq!(focused(&drv), Some(ten));
    assert!(h.controls.contains(&ten), "{:?}", h.controls);
}

/// Review L-c: what the screen showed of a run is its choices too: choices of another word in
/// the same places, a Space in the pass they come chooses nothing; once shown, it chooses.
#[test]
fn x4kit_a_space_on_choices_the_screen_has_not_shown_chooses_nothing() {
    let names =
        |word: &str| -> Vec<String> { (0..120).map(|k| format!("{word}-{k:03}")).collect() };
    let parts = |word: &str| {
        let names = names(word);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        vec![field("Name", "a"), one_of("Branch", &names), buttons()]
    };
    let mut h = Host::new("Move", 40, parts("branch"));
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, choice_id(id("one"), 1));
    h.parts = parts("other!");
    drv.frame(
        &mut h,
        vec![down(Key::Space, Modifiers::NONE)],
        Modifiers::NONE,
    );
    drv.idle(&mut h, 1);
    assert_eq!(h.one, None, "not shown when the Space came");
    drv.key(&mut h, Key::Space, Modifiers::NONE);
    assert_eq!(h.one, Some(1));
}

// ---------------------------------------------------------------------------------------------
// F-lost-line: a text shown whole.

/// A text longer than a narrow grid's row: three rows at 32 cells inside (a 40-column grid).
const LONG: &str =
    "`feature/long-name` has 12 commits on no other branch; 3 files lose their changes";

/// [`LONG`] shown whole, a blank, a row of any of several over two rows at 32 cells, a blank and
/// the buttons: eight rows inside at 40 columns, or seven with the choices scrolling in one.
fn whole_dialog() -> Host {
    let parts = vec![
        Part::Whole(LONG.into(), Ink::Text),
        Part::Blank,
        any_of("On", &["origin", "backup", "mirror"]),
        Part::Blank,
        buttons(),
    ];
    Host::new("Delete", 40, parts)
}

/// The box's inside, its rows' texts without the frame and the blanks at their ends, one line:
/// a text wrapped over rows reads as it was written.
fn inside(l: &Layer) -> String {
    (rows(l).iter())
        .map(|r| r.trim().trim_matches('║').trim())
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `h`'s box laid out on the window's grid now.
fn laid(drv: &Driver, h: &Host) -> Layout {
    dialog::layout(dialog::grid(&drv.ctx), &h.title, h.nominal, &h.parts)
}

/// F-lost-line: a text shown whole takes its rows from a run of choices before it is ever cut.
/// On a 40×11 grid [`LONG`] wraps over its three rows, every word shown, and the choices scroll in
/// one row (the wheel brings the next); the box stands whole. A text in its place loses its rows
/// there instead (`…`). The same cells in a terminal.
#[test]
fn x4kit_a_whole_text_takes_rows_from_a_run_before_it_is_cut() {
    let mut h = whole_dialog();
    let mut drv = Driver::new(40.0 * CELL.x, 11.0 * CELL.y);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Delete");
    assert!(inside(&l).contains(LONG), "cut:\n{:#?}", rows(&l));
    assert!(laid(&drv, &h).fits(), "{:#?}", rows(&l));
    let all = rows(&l).join("\n");
    assert!(all.contains("[ ] origin"), "{all}");
    assert!(!all.contains("[ ] mirror"), "the choices scroll:\n{all}");
    same_in_a_terminal(&drv);
    let first = place(&l, "[ ] origin");
    drv.wheel(&mut h, at_cell(first.x + 2, first.y), -1.0);
    let l = boxed(&drv, "Delete");
    let all = rows(&l).join("\n");
    assert!(all.contains("[ ] mirror"), "the wheel scrolls them:\n{all}");
    assert!(inside(&l).contains(LONG), "{all}");

    // A plain text gives its rows first, as ever: the choices stand whole.
    h.parts[0] = Part::Text(LONG.into(), Ink::Text);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Delete");
    assert!(
        rows(&l).join("\n").contains("[ ] mirror"),
        "{:#?}",
        rows(&l)
    );
    assert!(!inside(&l).contains(LONG), "{:#?}", rows(&l));
}

/// F-lost-line: on a grid too small for a text shown whole beside one row of each part that
/// gives way (40×10) the box does not stand whole ([`Layout::fits`]) and the text keeps every row;
/// a row more (40×11) and it stands whole. The same cells in a terminal.
#[test]
fn x4kit_a_grid_too_small_for_a_whole_text_does_not_fit() {
    let mut h = whole_dialog();
    let mut drv = Driver::new(40.0 * CELL.x, 10.0 * CELL.y);
    drv.idle(&mut h, 2);
    let layout = laid(&drv, &h);
    assert!(!layout.fits(), "{:#?}", rows(&boxed(&drv, "Delete")));
    let whole = dialog::wrap(LONG, 32);
    assert_eq!(&layout.texts()[..whole.len()], &whole[..], "never cut");
    same_in_a_terminal(&drv);
    drv.resize(40.0 * CELL.x, 11.0 * CELL.y);
    drv.idle(&mut h, 2);
    assert!(laid(&drv, &h).fits());
    assert!(inside(&boxed(&drv, "Delete")).contains(LONG));
    same_in_a_terminal(&drv);
}

// ---------------------------------------------------------------------------------------------
// F-wide-cut: texts wrapped by the cells an ambiguous-wide terminal lays them in.

/// A text one full row long at 52 cells inside (a 60-column grid), 16 of its letters Cyrillic:
/// one cell each on the grid, two in a terminal that draws a glyph of ambiguous width in two.
const CYRILLIC: &str = "`ветка-исправления` has 2 commits on no other branch";

/// F-wide-cut: laid out for an ambiguous-wide terminal (`dialog::layout_in`), a dialog's texts —
/// one shown whole, a plain one, a named value — wrap by the cells that terminal lays them in
/// (`dialog::width_in`), so each row prints whole there (`dialog::prints_whole`, the printer's own
/// walk); wrapped by the grid's cells the same text fills its row and the printer cuts it. Not
/// wide, it is `dialog::layout` exactly. On a grid too short for a plain text, its last row shown
/// is cut to `…` by the same cells, and prints whole too.
#[test]
fn x4kit_texts_wrap_by_the_cells_an_ambiguous_wide_terminal_lays_them_in() {
    let grid = |rows: u16| Grid {
        origin: Pos2::ZERO,
        cols: 60,
        rows,
    };
    let parts = vec![
        Part::Whole(CYRILLIC.into(), Ink::Text),
        Part::Blank,
        Part::Text(CYRILLIC.into(), Ink::Weak),
        Part::Named {
            name: "Branch".into(),
            value: CYRILLIC.into(),
            at: 8,
        },
        Part::Blank,
        buttons(),
    ];
    let narrow = dialog::layout_in(grid(30), "Delete", 40, &parts, false);
    // As before: 52 cells inside (60 columns less eight), seven rows, centred on 60×30.
    let pin = [
        Cells::new(1, 9, 56, 11),
        Cells::new(57, 10, 2, 11),
        Cells::new(3, 20, 56, 1),
    ];
    assert_eq!(narrow.covers(), pin);
    let named = ["`ветка-исправления` has 2 commits on no", "other branch"];
    assert_eq!(
        narrow.texts(),
        [CYRILLIC, CYRILLIC, "Branch", named[0], named[1]],
        "one row each, the value at 44 cells"
    );
    assert_eq!(narrow.width(), 52);
    assert_eq!(narrow.texts()[0], CYRILLIC, "one row");
    assert!(!dialog::prints_whole(CYRILLIC, Ink::Text, 52), "cut there");

    let wide = dialog::layout_in(grid(30), "Delete", 40, &parts, true);
    assert_eq!(wide.width(), 52);
    let rows = dialog::wrap_in(CYRILLIC, 52, true);
    let value = dialog::wrap_in(CYRILLIC, 44, true);
    // 52 cells as that terminal lays them: `ветка-исправления` with its backticks takes 35.
    let (r0, r1) = ("`ветка-исправления` has 2 commits on", "no other branch");
    let (v0, v1) = ("`ветка-исправления` has 2", "commits on no other branch");
    assert_eq!(wide.texts(), [r0, r1, r0, r1, "Branch", v0, v1]);
    assert_eq!(rows, [r0, r1]);
    assert_eq!(value, [v0, v1]);
    assert_eq!(rows.join(" "), CYRILLIC, "every word");
    for row in &rows {
        assert!(dialog::width_in(row, true) <= 52, "{row:?}");
        assert!(dialog::prints_whole(row, Ink::Text, 52), "{row:?}");
        assert!(dialog::prints_whole(row, Ink::Weak, 52), "{row:?}");
    }
    assert!(
        value.iter().all(|r| dialog::width_in(r, true) <= 44),
        "{value:?}"
    );

    // Too short for a plain text three rows long: its one row shown is cut by the cells that
    // terminal lays it in, `…` within its row.
    let long = format!("{CYRILLIC} {CYRILLIC}");
    let short = [Part::Text(long.clone(), Ink::Text), Part::Blank, buttons()];
    let cut = dialog::layout_in(grid(8), "Delete", 40, &short, true);
    assert_eq!(dialog::wrap_in(&long, 52, true).len(), 3);
    let first = &cut.texts()[0];
    assert!(first.ends_with('…'), "{:?}", cut.texts());
    assert!(dialog::width_in(first, true) <= 52, "{first:?}");
    assert!(dialog::prints_whole(first, Ink::Text, 52), "{first:?}");
}

/// The rows of the box `frame` as an ambiguous-wide terminal is sent the pass (`term::compose`,
/// then the real printer with its `wide` on), a letter it lays in two cells read once.
fn printed_wide(drv: &Driver, frame: Cells) -> Vec<String> {
    let screen = same_in_a_terminal(drv);
    let mut t = term::Term::new(std::io::sink(), true);
    t.wide = true;
    t.draw(&screen).expect("printed");
    let buf = t.shown().expect("printed");
    (frame.top()..frame.bottom())
        .map(|y| {
            (frame.left()..frame.right())
                .map(|x| buf[(x, y)].symbol())
                .collect()
        })
        .collect()
}

/// F-wide-cut: in an ambiguous-wide terminal a box's controls and list rows hold the blanks their
/// letters move into, in their own pen: a field's label, a row of choices' label and its words, a
/// check box's label, a list's row before its key and a button's label, all in Cyrillic, print
/// whole — the choice, the check box and the button with the keyboard (the bar's colours, a run of
/// their own) too. The same box in the window is laid out as before.
#[test]
fn x4kit_controls_and_lists_print_whole_in_an_ambiguous_wide_terminal() {
    let parts = || {
        vec![
            field("Имя ветки", "a"),
            one_of("Куда", &["origin", "резервный"]),
            check("Удалить и там", "on"),
            list(&[("ветка-исправления", "F2"), ("main", "")], 3),
            Part::Blank,
            Part::Buttons(vec![
                Button::new("Выполнить", id("ok")),
                Button::new("Cancel", id("cancel")),
            ]),
        ]
    };
    let texts = [
        "Имя ветки",
        "Куда",
        "( ) origin",
        "( ) резервный",
        "[ ] Удалить и там",
        "ветка-исправления",
        "F2",
        "[ Выполнить ]",
    ];
    let mut h = Host::new("Delete", 30, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    for on in [choice_id(id("one"), 1), id("on"), id("ok")] {
        focus(&mut drv, &mut h, on);
        assert_eq!(focused(&drv), Some(on));
        let printed = printed_wide(&drv, h.covers[0]);
        let all = printed.join("\n");
        for text in texts {
            assert!(all.contains(text), "{text:?} cut:\n{printed:#?}");
        }
        assert!(!all.contains('~'), "{printed:#?}");
    }

    let mut window = Host::new("Delete", 30, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    drv.idle(&mut window, 2);
    // As before: 30 cells inside (the nominal, which every part's words fit), seven rows.
    let pin = [
        Cells::new(12, 9, 34, 11),
        Cells::new(46, 10, 2, 11),
        Cells::new(14, 20, 34, 1),
    ];
    assert_eq!(window.covers, pin, "the window's box, as before");
    let l = boxed(&drv, "Delete");
    let all = rows(&l).join("\n");
    assert!(all.contains("( ) origin  ( ) резервный"), "{all}");
    assert!(all.contains("[ Выполнить ]  [ Cancel ]"), "{all}");
}

/// F-wide-cut: a title longer than its room is cut as ever — its end kept after `…` — by the
/// cells an ambiguous-wide terminal lays it in: the printer prints that cut (`…` as `~`) and the
/// end whole, never a cut of its own mid-letter.
#[test]
fn x4kit_a_long_title_is_cut_by_the_cells_an_ambiguous_wide_terminal_lays_it_in() {
    let title = "Удалить ветку исправления ошибок разбора путей в окне просмотра";
    let mut h = Host::new(title, 30, vec![Part::Blank, buttons()]);
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    let top = &printed_wide(&drv, h.covers[0])[0];
    let at = top.find(" ~").expect("the kit's cut") + 2;
    let end = top[at..].split(" =").next().unwrap_or_default();
    assert!(
        title.ends_with(end) && end.ends_with("в окне просмотра"),
        "{top:?}"
    );
    assert_eq!(top.matches('~').count(), 1, "{top:?}");
}

/// F-wide-cut, F-wide-rest: whether a box's rows that scroll print whole in an ambiguous-wide
/// terminal is judged for the width they are wrapped at, as they are drawn there, and kept for
/// that width only: the same rows, shared as a caller keeps them, laid out at 38 cells inside (46
/// columns) — a word split hard after `ветка` — then at 40 (48 columns), where the split takes
/// `ветка─`, then at 38 again. Drawn with the box line's stand-in, each prints whole at both;
/// as written — how a line of what is lost is judged — the box line would end the run of
/// `ветка` at 40, and the printer would cut it.
#[test]
fn x4kit_rows_that_scroll_are_judged_at_each_width() {
    let word = format!("refs/heads/{}ветка──исправления", "a".repeat(17));
    let rows = Wrapped::new(vec![(format!("{word}: b4fb4eed → deleted"), Ink::Text)]);
    let parts = [Part::Wrapped {
        rows,
        most: 10,
        top: 0,
    }];
    let at = |cols: u16| {
        let grid = Grid {
            origin: Pos2::ZERO,
            cols,
            rows: 40,
        };
        dialog::layout_in(grid, "Delete", 30, &parts, true)
    };
    let mut seen = vec![];
    for cols in [46, 48, 46, 48] {
        let laid = at(cols);
        let first = laid.scroll_rows()[0].clone();
        let written = dialog::prints_whole(&first, Ink::Text, laid.width());
        seen.push((laid.width(), laid.scroll_prints_whole(), written));
    }
    let want = [
        (38, true, true),
        (40, true, false),
        (38, true, true),
        (40, true, false),
    ];
    assert_eq!(seen, want);
    assert!(at(46).scroll_rows()[0].ends_with("ветка"), "split after it");
    assert!(at(48).scroll_rows()[0].ends_with("ветка─"));
}

/// A window that records, inside each of its passes, whether a pass runs (`cells::in_pass`), the
/// pass's terminal as a layout without its context reads it (`cells::pass_wide`) and as its
/// context says it (`cells::ambiguous_wide`).
#[derive(Default)]
struct PassProbe {
    seen: Vec<(bool, bool, bool)>,
}

impl Window for PassProbe {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let wide = cells::ambiguous_wide(ui.ctx());
        self.seen.push((cells::in_pass(), cells::pass_wide(), wide));
    }

    fn ready(&self) -> bool {
        true
    }
}

/// F-wide-cut: inside a pass of the test kit's driver — every context `chrome::install` sets up —
/// a pass runs and a layout without its context reads the pass's own terminal: an ambiguous-wide
/// one's, then a window's on the same thread. Between passes none runs.
#[test]
fn x4kit_a_pass_says_it_runs_and_its_terminal() {
    let mut wide = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&wide.ctx, true);
    let mut probe = PassProbe::default();
    wide.idle(&mut probe, 1);
    assert_eq!(probe.seen.last(), Some(&(true, true, true)));
    assert!(!cells::in_pass(), "between passes");
    let mut window = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    let mut probe = PassProbe::default();
    window.idle(&mut probe, 1);
    assert_eq!(probe.seen.last(), Some(&(true, false, false)));
    assert!(!cells::in_pass(), "between passes");
}

// ---------------------------------------------------------------------------------------------
// F-wide-rest: what the kit still laid out by the grid's cells in an ambiguous-wide terminal.

/// The pass as an ambiguous-wide terminal shows it (`same_in_a_terminal`, then the real printer
/// with its `wide` on): the screen composed, the printed screen — a letter laid in two cells
/// holding nothing in its second — and where the printer put the caret.
fn printed_screen(drv: &Driver) -> (Screen, Buffer, Option<Position>) {
    let (screen, t) = printer(drv);
    let printed = t.shown().expect("printed").clone();
    (screen, printed, t.cursor())
}

/// The pass composed (`same_in_a_terminal`) and the ambiguous-wide terminal's printer that
/// printed it, which knows the grid's column of each cell it shows (`Term::grid_column`).
fn printer(drv: &Driver) -> (Screen, term::Term<std::io::Sink>) {
    let screen = same_in_a_terminal(drv);
    let mut t = term::Term::new(std::io::sink(), true);
    t.wide = true;
    t.draw(&screen).expect("printed");
    (screen, t)
}

/// The field `name`'s caret, as its engine holds it.
fn caret_of(drv: &Driver, name: &str) -> Option<usize> {
    let state = egui::text_edit::TextEditState::load(&drv.ctx, id(name))?;
    state.cursor.char_range().map(|r| r.primary.index.0)
}

/// Row `y` of a printed screen as text, a letter laid in two cells read once.
fn printed_row(buf: &Buffer, y: u16) -> String {
    (buf.area.left()..buf.area.right())
        .map(|x| buf[(x, y)].symbol())
        .collect()
}

/// Where `text` first stands on row `y` of a printed screen: the terminal's cell its first glyph
/// is printed in.
fn printed_at(buf: &Buffer, y: u16, text: &str) -> Option<u16> {
    let (mut s, mut cols) = (String::new(), vec![]);
    for x in buf.area.left()..buf.area.right() {
        for ch in buf[(x, y)].symbol().chars() {
            s.push(ch);
            cols.push(x);
        }
    }
    let start = s.find(text)?;
    Some(cols[s[..start].chars().count()])
}

/// The field `name`'s caret and selection: from character `anchor` to `caret`.
fn select(drv: &mut Driver, h: &mut Host, name: &str, (anchor, caret): (usize, usize)) {
    let mut state = egui::text_edit::TextEditState::load(&drv.ctx, id(name)).unwrap_or_default();
    let range = egui::text::CCursorRange::two(
        egui::text::CCursor::new(anchor),
        egui::text::CCursor::new(caret),
    );
    state.cursor.set_char_range(Some(range));
    state.store(&drv.ctx, id(name));
    drv.idle(h, 2);
}

/// F-wide-rest 4: what a field holds, in an ambiguous-wide terminal, with the caret where its
/// character is printed. `Имя` before a field of a 30-cell box on a 60×30 grid:
/// - typed `ветка`, the caret after it: printed whole, the caret on the cell after its `а`;
/// - `ветка.txt`, its stem selected as F2 opens a rename (the bar's colours, a run of its own):
///   printed whole, the caret on `.`;
/// - a name longer than the field as that terminal lays it, the caret at its end: the field shows
///   as much of its end as it lays whole, the caret on the cell after its last letter;
/// - `ветка`, all of it selected, the caret at its start or at its end.
///
/// The printer cuts none of them. Not wide, the field shows them as ever.
#[test]
fn x4kit_a_fields_text_and_caret_print_whole_in_an_ambiguous_wide_terminal() {
    let parts = || vec![field("Имя", "a"), Part::Blank, buttons()];
    let long = "ветка-исправления-ошибок";
    let cases: [(&str, (usize, usize)); 5] = [
        ("ветка", (5, 5)),
        ("ветка.txt", (0, 5)),
        (long, (24, 24)),
        ("ветка", (5, 0)),
        ("ветка", (0, 5)),
    ];
    for (text, (anchor, caret)) in cases {
        let mut h = Host::new("Rename", 30, parts());
        h.a = text.to_string();
        let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
        cells::set_ambiguous_wide(&drv.ctx, true);
        drv.idle(&mut h, 2);
        focus(&mut drv, &mut h, id("a"));
        select(&mut drv, &mut h, "a", (anchor, caret));
        let (screen, printed, at) = printed_screen(&drv);
        let field = place(&boxed(&drv, "Rename"), "Имя");
        let y = field.y;
        let shown_row = printed_row(&printed, y);
        assert!(
            term::prints_whole(&screen.buf, y),
            "{text:?}: {shown_row:?}"
        );
        let at = at.expect("the caret");
        assert_eq!(at.y, y, "{text:?}");
        let (shown, before) = match (text, caret) {
            ("ветка", 0) => ("ветка", ""),
            ("ветка", _) => ("ветка", "ветка"),
            ("ветка.txt", _) => ("ветка.txt", "ветка"),
            _ => ("ошибок", "ошибок"),
        };
        let start = printed_at(&printed, y, shown);
        let start = start.unwrap_or_else(|| panic!("{shown:?} in {shown_row:?}"));
        let after = start + dialog::width_in(before, true) as u16;
        assert_eq!(
            at.x, after,
            "{text:?}: the caret after {before:?} in {shown_row:?}"
        );
        if text == long {
            assert!(shown_row.contains("-ошибок"), "{shown_row:?}");
        }
    }

    // Typed, one letter in one pass, past what the field holds as that terminal lays it — and a
    // name of Latin and Cyrillic words past it: in that very pass the letter typed is printed
    // and the caret after it, the printer cutting nothing.
    for (before, typed) in [("ветка-испра", "в"), ("fix ветка parser ош", "и")] {
        let mut h = Host::new("Rename", 30, parts());
        h.a = before.to_string();
        let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
        cells::set_ambiguous_wide(&drv.ctx, true);
        drv.idle(&mut h, 2);
        focus(&mut drv, &mut h, id("a"));
        let n = before.chars().count();
        select(&mut drv, &mut h, "a", (n, n));
        drv.frame(&mut h, vec![Event::Text(typed.into())], Modifiers::NONE);
        assert_eq!(h.a, format!("{before}{typed}"));
        let (screen, printed, at) = printed_screen(&drv);
        let y = place(&boxed(&drv, "Rename"), "Имя").y;
        let shown_row = printed_row(&printed, y);
        assert!(term::prints_whole(&screen.buf, y), "{shown_row:?}");
        let end = format!("{}{typed}", &before[before.len() - "ош".len()..]);
        let start = printed_at(&printed, y, &end);
        let start = start.unwrap_or_else(|| panic!("{end:?} in {shown_row:?}"));
        let after = start + dialog::width_in(&end, true) as u16;
        assert_eq!(
            at.map(|c| c.x),
            Some(after),
            "after {typed:?} in {shown_row:?}"
        );
    }

    // A click where the terminal shows `.txt` after the selected stem lands there too: the engine
    // places each glyph where the field draws it, the cells the stem's letters take included, and
    // a click comes back by the grid's column the printer says it shows.
    let mut h = Host::new("Rename", 30, parts());
    h.a = "ветка.txt".to_string();
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("a"));
    select(&mut drv, &mut h, "a", (0, 5));
    let (_, t) = printer(&drv);
    let y = place(&boxed(&drv, "Rename"), "Имя").y;
    let dot = printed_at(t.shown().expect("printed"), y, ".txt").expect("the dot");
    // The `t` after it: the engine puts the caret on either side of it — not past the text, where
    // the grid's column would be without the stem's cells.
    let col = t.grid_column(dot + 1, y);
    drv.click(&mut h, at_cell(col, y));
    drv.idle(&mut h, 1);
    let caret = caret_of(&drv, "a");
    assert!(
        matches!(caret, Some(6 | 7)),
        "{caret:?}: on `t`, column {col}"
    );

    // Not wide: as before, the field's text from its first cell, by the grid's cells.
    let mut h = Host::new("Rename", 30, parts());
    h.a = long.to_string();
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("a"));
    select(&mut drv, &mut h, "a", (24, 24));
    let l = boxed(&drv, "Rename");
    let label = place(&l, "Имя");
    let all = row(&l, label.y);
    assert!(all.contains(&format!("Имя {long}")), "{all:?}");
}

/// F-wide-rest 6: a choice wider than its row is clipped to the row as in the window — and, in an
/// ambiguous-wide terminal, by the cells that terminal lays it in, ending in sopen's own `…`
/// (printed as `~`): the printer does not cut it again.
#[test]
fn x4kit_a_choice_wider_than_its_row_is_cut_by_the_kit_in_an_ambiguous_wide_terminal() {
    let word = "ветка-исправления-ошибок-разбора-путей";
    let parts = || vec![one_of("", &[word]), Part::Blank, buttons()];
    let mut h = Host::new("Push", 20, parts());
    let mut drv = Driver::new(40.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    let (screen, printed, _) = printed_screen(&drv);
    let choice = place(&boxed(&drv, "Push"), "( ) ");
    let shown = printed_row(&printed, choice.y);
    assert!(term::prints_whole(&screen.buf, choice.y), "{shown:?}");
    assert_eq!(shown.matches('~').count(), 1, "the kit's `…`: {shown:?}");
    let kept = shown.split("( ) ").nth(1).and_then(|r| r.split('~').next());
    let kept = kept.unwrap_or_default();
    assert!(
        word.starts_with(kept) && kept.chars().count() > 8,
        "{shown:?}"
    );

    // Not wide: clipped to the row as ever, no `…`.
    let mut h = Host::new("Push", 20, parts());
    let mut drv = Driver::new(40.0 * CELL.x, 30.0 * CELL.y);
    drv.idle(&mut h, 2);
    let l = boxed(&drv, "Push");
    let at = place(&l, "( ) ");
    let all = row(&l, at.y);
    assert!(
        all.contains("( ) ветка-исправления") && !all.contains('…'),
        "{all:?}"
    );
}

/// A name with two box lines in a row, which the printer takes for sopen's own frame — so the run
/// of letters before them ends there, with no blank to move into — but where a box line stands
/// between two letters, as in `a─b`, a name's.
const BOXED: &str = "ветка──x";

/// F-wide-rest 5: in an ambiguous-wide terminal a box line the printer takes for a frame's ends a
/// run early, so the letters before it find no blank. In a box's title, its controls — a check
/// box, a choice, a button — a choice's label, a list's row, a field's label, a value after its
/// name and the delete question's text, it is drawn as the stand-in that printer sends for it
/// (10 §10: `-`), so the run goes on to its blanks: each prints whole, `ветка--x`; the list's
/// Cyrillic key, right-aligned as laid there, too. In the window and a terminal that draws such a
/// glyph in one cell, each says `ветка──x` as before.
#[test]
fn x4kit_box_lines_in_a_name_end_no_run_in_an_ambiguous_wide_terminal() {
    let parts = || {
        vec![
            Part::Held(format!("Delete {BOXED}?"), Ink::Text, id("held")),
            Part::Named {
                name: "Ветка".into(),
                value: BOXED.into(),
                at: 8,
            },
            check(BOXED, "on"),
            one_of(BOXED, &[BOXED]),
            list(&[(BOXED, "ключ")], 3),
            field(BOXED, "a"),
            Part::Blank,
            Part::Buttons(vec![
                Button::new(BOXED, id("ok")),
                Button::new("Cancel", id("cancel")),
            ]),
        ]
    };
    let title = format!("Удалить {BOXED}");
    let mut h = Host::new(&title, 30, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    let (screen, printed, _) = printed_screen(&drv);
    let frame = h.covers[0];
    let mut named = 0;
    for y in frame.top()..frame.bottom() {
        let shown = printed_row(&printed, y);
        assert!(term::prints_whole(&screen.buf, y), "row {y}: {shown:?}");
        assert!(!shown.contains("ветка~"), "row {y}: {shown:?}");
        named += shown.matches("ветка--x").count();
    }
    // The title, the question, the value, the check box, the choice's label and its word, the
    // list's row, the field's label and the button; the list's key at the row's right end, whole.
    assert_eq!(named, 9, "every one whole");
    // The row's last blank and the box's margin after it, then the border.
    let key = printed_row(&printed, place(&boxed(&drv, "Удалить"), "ключ").y);
    assert!(key.contains("ключ  |"), "{key:?}");

    let mut h = Host::new(&title, 30, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    drv.idle(&mut h, 2);
    let all = rows(&boxed(&drv, "Удалить")).join("\n");
    assert_eq!(all.matches(BOXED).count(), 9, "as before:\n{all}");
}

/// F-wide-rest 5: a box's texts — a plain one and its rows that scroll — draw a box line their
/// printer takes for a frame's as the stand-in it sends there, so the run goes on to their
/// blanks: in an ambiguous-wide terminal each prints whole, `ветка--x`, and each row is judged so
/// (`Layout::scroll_prints_whole`). A text shown whole — the line of what is lost where its box
/// runs — is drawn as written, `░` as the printer sends it. Not wide, each as before.
#[test]
fn x4kit_a_boxs_texts_print_box_lines_whole_in_an_ambiguous_wide_terminal() {
    let rows = Wrapped::new(vec![
        (format!("{BOXED}: b4fb4eed → deleted"), Ink::Text),
        (format!("git branch -d '{BOXED}'"), Ink::Weak),
    ]);
    let parts = || {
        vec![
            Part::Text(format!("Delete {BOXED} and its 2 commits?"), Ink::Text),
            Part::Whole("x ░tmp has 2 commits on no other branch".into(), Ink::Error),
            Part::Blank,
            Part::Wrapped {
                rows: rows.clone(),
                most: 4,
                top: 0,
            },
            Part::Blank,
            buttons(),
        ]
    };
    let mut h = Host::new("Delete", 40, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    let (screen, printed, _) = printed_screen(&drv);
    let frame = h.covers[0];
    let mut named = 0;
    for y in frame.top()..frame.bottom() {
        let shown = printed_row(&printed, y);
        assert!(term::prints_whole(&screen.buf, y), "row {y}: {shown:?}");
        named += shown.matches("ветка--x").count();
    }
    assert_eq!(named, 3, "the text and both rows that scroll");
    let whole: String = (frame.top()..frame.bottom())
        .map(|y| printed_row(&printed, y))
        .collect();
    assert!(
        whole.contains("x ░tmp has 2 commits"),
        "as written: {whole}"
    );
    let grid = Grid {
        origin: Pos2::ZERO,
        cols: 60,
        rows: 30,
    };
    let laid = dialog::layout_in(grid, "Delete", 40, &parts(), true);
    assert!(laid.scroll_prints_whole(), "the rows judged as drawn");

    let mut h = Host::new("Delete", 40, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    drv.idle(&mut h, 2);
    let all = rows_of(&boxed(&drv, "Delete"));
    assert_eq!(all.matches(BOXED).count(), 3, "as before:\n{all}");
    assert!(all.contains("x ░tmp has 2 commits"), "{all}");
}

/// The rows of a box's layer, one text.
fn rows_of(l: &Layer) -> String {
    rows(l).join("\n")
}

/// The field `a` of a 30-cell box on a 60×30 grid in an ambiguous-wide terminal, holding `text`,
/// with the keyboard and the selection `(anchor, caret)`.
fn wide_field(text: &str, (anchor, caret): (usize, usize)) -> (Host, Driver) {
    let mut h = Host::new(
        "Rename",
        30,
        vec![field("Имя", "a"), Part::Blank, buttons()],
    );
    h.a = text.to_string();
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("a"));
    select(&mut drv, &mut h, "a", (anchor, caret));
    (h, drv)
}

/// F-wide-rest 4, the field's edges, in an ambiguous-wide terminal, on a name longer than the
/// field as that terminal lays it:
/// - all of it selected, the caret at its start: the selection runs past the field's end, and
///   what shows of it prints whole, the caret on its first letter;
/// - its stem selected as F2 opens it, the caret at the stem's end — at the field's last cell,
///   where egui keeps a caret it scrolled to — the stem's start scrolled out: the selection's last
///   letter is printed right before `.`, no cell between them, and the caret is on `.`;
/// - the caret at its end, then two to the left, a click past the end of what the field shows —
///   where the cells hold only blanks — puts the caret at its end, as in the window.
#[test]
fn x4kit_a_fields_edges_print_whole_in_an_ambiguous_wide_terminal() {
    let long = "ветка-исправления-ошибок-разбора";
    let n = long.chars().count();
    let (_, drv) = wide_field(long, (n, 0));
    let (screen, printed, at) = printed_screen(&drv);
    let y = place(&boxed(&drv, "Rename"), "Имя").y;
    let row = printed_row(&printed, y);
    assert!(term::prints_whole(&screen.buf, y), "{row:?}");
    let first = printed_at(&printed, y, "ветка").unwrap_or_else(|| panic!("{row:?}"));
    assert_eq!(at.map(|c| c.x), Some(first), "{row:?}");

    let name = "ветка-исправления-ошибок.txt";
    let stem = name.chars().count() - 4;
    let (_, drv) = wide_field(name, (0, stem));
    let (screen, printed, at) = printed_screen(&drv);
    let row = printed_row(&printed, y);
    assert!(term::prints_whole(&screen.buf, y), "{row:?}");
    let k = printed_at(&printed, y, "к.").unwrap_or_else(|| panic!("no gap: {row:?}"));
    assert_eq!(at.map(|c| c.x), Some(k + 2), "the caret on `.`: {row:?}");

    let (mut h, mut drv) = wide_field(long, (n, n));
    for _ in 0..2 {
        drv.key(&mut h, Key::ArrowLeft, Modifiers::NONE);
    }
    assert_eq!(caret_of(&drv, "a"), Some(n - 2));
    let (_, t) = printer(&drv);
    let field = place(&boxed(&drv, "Rename"), "Имя");
    let past = field.x + 29;
    let col = t.grid_column(past, y);
    drv.click(&mut h, at_cell(col, y));
    drv.idle(&mut h, 1);
    assert_eq!(caret_of(&drv, "a"), Some(n), "a click at column {col}");
}

/// F-wide-rest 4, the message field, in an ambiguous-wide terminal: what it holds is wrapped by
/// the cells that terminal lays it in — a row of Cyrillic words never runs past the field's room
/// there — each letter laid in two cells by the field itself, its second marked, the selection's
/// too, and the caret printed after the last letter. Every row of the field prints whole, and an
/// idle pass lays nothing again (F-box-jump's bound). Not wide, it wraps by the grid's cells as
/// before.
#[test]
fn x4kit_the_messages_rows_and_caret_print_whole_in_an_ambiguous_wide_terminal() {
    let text = "Исправить разбор путей в окне просмотра\nи в списке веток после переименования";
    let n = text.chars().count();
    for (anchor, caret) in [(n, n), (0, 9), (n, n - 6)] {
        // Rows enough for all of it, as that terminal wraps it (six).
        let mut h = message_dialog(8, 40);
        h.message = text.to_string();
        let mut drv = Driver::new(640.0, 400.0);
        cells::set_ambiguous_wide(&drv.ctx, true);
        drv.idle(&mut h, 2);
        focus(&mut drv, &mut h, id("message"));
        let mut state =
            egui::text_edit::TextEditState::load(&drv.ctx, id("message")).unwrap_or_default();
        let range = egui::text::CCursorRange::two(
            egui::text::CCursor::new(anchor),
            egui::text::CCursor::new(caret),
        );
        state.cursor.set_char_range(Some(range));
        state.store(&drv.ctx, id("message"));
        drv.idle(&mut h, 2);
        let (screen, printed, at) = printed_screen(&drv);
        let frame = h.covers[0];
        for y in frame.top()..frame.bottom() {
            let row = printed_row(&printed, y);
            assert!(
                term::prints_whole(&screen.buf, y),
                "{caret}: row {y}: {row:?}"
            );
        }
        let all: String = (frame.top()..frame.bottom())
            .map(|y| printed_row(&printed, y))
            .collect::<Vec<_>>()
            .join("\n");
        for word in text.split_whitespace() {
            assert!(all.contains(word), "{word:?} whole:\n{all}");
        }
        let at = at.expect("the caret");
        let before = &text[..text
            .char_indices()
            .nth(caret)
            .map_or(text.len(), |(i, _)| i)];
        let last = before.split_whitespace().next_back().unwrap_or_default();
        let start = printed_at(&printed, at.y, last).unwrap_or_else(|| panic!("{last:?}\n{all}"));
        let end = start + dialog::width_in(last, true) as u16;
        let want = if before.ends_with(' ') { end + 1 } else { end };
        assert_eq!(at.x, want, "{caret}: the caret after {last:?}:\n{all}");
        // An idle pass lays nothing again: the rows and the galley kept for this terminal.
        work::take();
        drv.idle(&mut h, 1);
        let done = work::take();
        assert_eq!(done.glyphs, 0, "{done:?}");
        assert!(done.cut <= n, "only what is drawn: {done:?}");
    }

    let mut h = message_dialog(4, 40);
    h.message = text.to_string();
    let mut drv = Driver::new(640.0, 400.0);
    drv.idle(&mut h, 2);
    let all = rows(&boxed(&drv, "Commit")).join("\n");
    assert!(
        all.contains("Исправить разбор путей в окне просмотра"),
        "as before:\n{all}"
    );
}

/// F-wide-rest 4, 5: what needs no stand-in keeps its glyphs. Not wide, a box with `a╌b`, `░x`
/// and `x──y` in a text and its rows that scroll is laid out exactly as written; in an
/// ambiguous-wide terminal a row with no letter that needs a blank before such a glyph keeps it
/// too (`git branch -D ░x`, as the printer sends it), while `x──y`'s lines are its stand-ins
/// there, as the printer sends them anyway.
#[test]
fn x4kit_glyphs_that_need_no_stand_in_keep_theirs() {
    let rows = Wrapped::new(vec![
        ("git branch -D ░x".to_string(), Ink::Text),
        ("refs/heads/x──y: b4fb4eed → deleted".to_string(), Ink::Text),
    ]);
    let parts = || {
        vec![
            Part::Text("Delete a╌b?".into(), Ink::Text),
            Part::Blank,
            Part::Wrapped {
                rows: rows.clone(),
                most: 4,
                top: 0,
            },
            Part::Blank,
            buttons(),
        ]
    };
    let mut h = Host::new("Delete", 40, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    drv.idle(&mut h, 2);
    let all = rows_of(&boxed(&drv, "Delete"));
    for written in [
        "Delete a╌b?",
        "git branch -D ░x",
        "refs/heads/x──y: b4fb4eed → deleted",
    ] {
        assert!(all.contains(written), "{written:?}:\n{all}");
    }

    let mut h = Host::new("Delete", 40, parts());
    let mut drv = Driver::new(60.0 * CELL.x, 30.0 * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    let (_, printed, _) = printed_screen(&drv);
    let frame = h.covers[0];
    let all: String = (frame.top()..frame.bottom())
        .map(|y| printed_row(&printed, y))
        .collect::<Vec<_>>()
        .join("\n");
    for shown in [
        "Delete a╌b?",
        "git branch -D ░x",
        "refs/heads/x--y: b4fb4eed → deleted",
    ] {
        assert!(all.contains(shown), "{shown:?}:\n{all}");
    }
}

/// F-wide-rest 7: the caret where the terminal prints its character, by every way it moves in a
/// field and a message field in an ambiguous-wide terminal:
/// - an IME's composition committed, `ё`: printed after it;
/// - a click on either cell of a laid letter, through the engine: on its first, the caret before
///   it; on its second, after it, as on a glyph's halves in the window;
/// - a click on a message field's row, on the second cell of a letter: the caret after it there.
#[test]
fn x4kit_the_caret_follows_ime_and_clicks_in_an_ambiguous_wide_terminal() {
    let (mut h, mut drv) = wide_field("ветка", (5, 5));
    let ime = |e| Event::Ime(e);
    let events = vec![
        ime(egui::ImeEvent::Preedit {
            text: "ё".into(),
            active_range_chars: None,
        }),
        ime(egui::ImeEvent::Commit("ё".into())),
    ];
    drv.frame(&mut h, events, Modifiers::NONE);
    drv.idle(&mut h, 1);
    assert_eq!(h.a, "веткаё");
    let (_, printed, at) = printed_screen(&drv);
    let y = place(&boxed(&drv, "Rename"), "Имя").y;
    let start = printed_at(&printed, y, "веткаё").expect("printed");
    assert_eq!(at.map(|c| c.x), Some(start + 12), "after `ё`");

    // Clicks on `т`'s two cells (the third letter): before it, then after it.
    for (half, want) in [(0u16, 2usize), (1, 3)] {
        let (_, t) = printer(&drv);
        let col = t.grid_column(start + 4 + half, y);
        drv.click(&mut h, at_cell(col, y));
        drv.idle(&mut h, 1);
        assert_eq!(caret_of(&drv, "a"), Some(want), "half {half}, column {col}");
        let (_, _, at) = printed_screen(&drv);
        assert_eq!(at.map(|c| c.x), Some(start + 2 * want as u16));
    }

    let text = "ветка\nисправления";
    let mut h = message_dialog(4, 40);
    h.message = text.into();
    let mut drv = Driver::new(640.0, 400.0);
    cells::set_ambiguous_wide(&drv.ctx, true);
    drv.idle(&mut h, 2);
    focus(&mut drv, &mut h, id("message"));
    let (_, t) = printer(&drv);
    let printed = t.shown().expect("printed").clone();
    let row = (0..printed.area.height)
        .find(|&y| printed_at(&printed, y, "исправления").is_some())
        .expect("the second row");
    let x = printed_at(&printed, row, "исправления").unwrap();
    // `с`'s second cell, the third letter's: the caret after it, 6 + 3 characters in.
    let col = t.grid_column(x + 5, row);
    drv.click(&mut h, at_cell(col, row));
    drv.idle(&mut h, 1);
    let caret = |drv: &Driver| {
        let state = egui::text_edit::TextEditState::load(&drv.ctx, id("message")).unwrap();
        state.cursor.char_range().unwrap().primary.index.0
    };
    assert_eq!(caret(&drv), 6 + 3);
    let (_, _, at) = printed_screen(&drv);
    assert_eq!(at, Some(Position::new(x + 6, row)));
}
