//! M40-split (10 §4): the line between the panels, dragged — the split read off the screen as a
//! terminal lays it (`term::compose`), so what is checked is where the two frames stand and not
//! what the browser says of them. The drag's events are raw passes of the test's own: a press, a
//! move and a release each in a pass, or several in one, as a window gets them. The same drag
//! through a terminal's bytes is `term::tests::split`'s; the menu that opens over the other side
//! after one is `x1a`'s (F-menu-own).

use super::s2::{small, Gx};
use super::s5::{open_tree, with_tree};
use super::*;
use crate::git::history::fixture;
use crate::gui::browser::switch_state;
use crate::gui::{cells, term};

/// The screen's cells, and how many columns it has.
pub(super) fn screen(fx: &Fx) -> (cells::Buffer, u16) {
    let ctx = &fx.drv.ctx;
    let size = ctx.content_rect().size();
    let (cols, rows) = ((size.x / 8.0) as u16, (size.y / 16.0) as u16);
    (
        term::compose(ctx, &cells::layers(ctx), cols, rows).buf,
        cols,
    )
}

/// The column the right frame starts at: the one place on the frames' top row (the screen's
/// second) where a frame's corner ends and another's begins.
pub(super) fn split(fx: &Fx) -> u16 {
    let (buf, cols) = screen(fx);
    let is = |x: u16, corners: [&str; 2]| corners.contains(&buf[(x, 1)].symbol());
    let at: Vec<u16> = (1..cols)
        .filter(|&x| is(x - 1, ["┐", "╗"]) && is(x, ["┌", "╔"]))
        .collect();
    let row = cells::row_text(&buf, 1).0;
    assert_eq!(at.len(), 1, "two frames side by side: {row}");
    assert!(is(0, ["┌", "╔"]) && is(cols - 1, ["┐", "╗"]), "{row}");
    at[0]
}

/// The centre of the screen's cell (`x`, `y`), in points.
pub(super) fn at(x: u16, y: u16) -> Pos2 {
    Pos2::new(f32::from(x) * 8.0 + 4.0, f32::from(y) * 16.0 + 8.0)
}

pub(super) fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Fx {
    pub(super) fn sp_pass(&mut self, events: Vec<Event>) {
        self.drv.frame(&mut self.b, events, Modifiers::NONE);
    }

    /// The pointer comes to a cell and the button goes down there: two passes.
    pub(super) fn sp_press(&mut self, x: u16, y: u16) {
        self.sp_pass(vec![Event::PointerMoved(at(x, y))]);
        self.sp_pass(vec![button(at(x, y), true)]);
    }

    pub(super) fn sp_move(&mut self, x: u16, y: u16) {
        self.sp_pass(vec![Event::PointerMoved(at(x, y))]);
    }

    pub(super) fn sp_release(&mut self, x: u16, y: u16) {
        self.sp_pass(vec![button(at(x, y), false)]);
    }

    /// A whole drag from cell (`from`, `y`) to column `to`, a pass an event.
    pub(super) fn sp_drag(&mut self, from: u16, to: u16, y: u16) {
        self.sp_press(from, y);
        self.sp_move(to, y);
        self.sp_release(to, y);
    }

    pub(super) fn sp_sized(&mut self, cols: u16) {
        self.drv.resize(f32::from(cols) * 8.0, 700.0);
        self.drv.idle(&mut self.b, 3);
        self.settle();
    }

    /// F4 on `name`, and the editor open and drawn.
    pub(super) fn sp_edit(&mut self, name: &str) {
        self.select(name);
        self.settle();
        self.key(Key::F4);
        self.drv
            .until(&mut self.b, 20, |b| b.editing.is_some() && b.ready());
        self.drv.idle(&mut self.b, 2);
    }
}

/// What a drag of the line leaves as it was: what one of a scroll bar's does ([`still`]), and
/// where each list, the git panel and the tree are scrolled to.
pub(super) fn kept(fx: &Fx) -> String {
    let b = &fx.b;
    let tops = b.panels.each_ref().map(|p| p.top);
    let tree = b.tree.as_ref().map(|t| t.view.top);
    let git: Vec<_> = (b.git.panels.iter()).map(|p| p.view.bar_place()).collect();
    format!("{} tops {tops:?} git's {git:?} tree's {tree:?}", still(fx))
}

/// What a scroll bar's drag leaves as it was: the active side, each list's bar and selection, the
/// git panel's bar, the tree's, who has the keyboard, the editor's caret and selection, and that
/// nothing opened.
pub(super) fn still(fx: &Fx) -> String {
    let b = &fx.b;
    let lists = b.panels.each_ref();
    format!(
        "active {} lists {:?} git {:?} tree {:?} keyboard {:?} editor {:?} open {:?}",
        b.active,
        lists.map(|p| (p.highlight, p.selection().len())),
        (b.git.panels.iter())
            .map(|p| p.view.bar_place().0)
            .collect::<Vec<_>>(),
        b.tree.as_ref().map(|t| t.view.bar),
        (b.git.focus, fx.drv.ctx.memory(|m| m.focused())),
        (b.editing.as_ref()).map(|e| (e.focus, e.view.editor().caret(), e.view.editor().shown())),
        (b.viewer.is_some(), b.opening.is_some(), b.git.wide),
    )
}

/// The line under the button follows the pointer in the pass each move comes in, both sides'
/// widths with it, whatever row the pointer is on; a press alone moves nothing; it stops at 27
/// columns a side, the pointer past them and past the window too; and let go, it stays.
#[test]
fn m40_split_the_line_follows_the_pointer_live_and_stops_at_27_a_side() {
    let mut fx = fixture();
    assert_eq!(split(&fx), 62, "125 columns: half, the odd one the right's");
    fx.sp_press(62, 10);
    assert_eq!(split(&fx), 62, "a press alone");
    fx.sp_move(72, 10);
    assert_eq!(split(&fx), 72, "ten columns to the right, in that pass");
    fx.sp_move(52, 30);
    assert_eq!(split(&fx), 52, "and to the left, on another row");
    for (x, want) in [(27, 27), (26, 27), (3, 27), (98, 98), (99, 98), (124, 98)] {
        fx.sp_move(x, 10);
        assert_eq!(split(&fx), want, "the pointer at column {x}");
    }
    for (x, want) in [(-40.0, 27), (1100.0, 98)] {
        fx.sp_pass(vec![Event::PointerMoved(Pos2::new(x, 100.0))]);
        assert_eq!(split(&fx), want, "the pointer {x} points along, outside");
    }
    // The pointer gone from the window with the button down: the drag goes on when it is back.
    fx.sp_pass(vec![Event::PointerGone]);
    fx.sp_move(70, 10);
    assert_eq!(split(&fx), 70);
    fx.sp_release(70, 10);
    fx.sp_move(40, 10);
    assert_eq!(split(&fx), 70, "let go");
}

/// The share is of the columns: a resize keeps it, a grid too narrow for two sides of 27 is
/// halves with no line to drag, and the share is there again when the window is wide enough. A
/// split nobody dragged stays halves at every width.
#[test]
fn m40_split_a_resize_keeps_the_share_and_a_narrow_window_has_no_line() {
    let mut fx = fixture();
    for (cols, half) in [(200, 100), (53, 26), (125, 62)] {
        fx.sp_sized(cols);
        assert_eq!(split(&fx), half, "{cols} columns, never dragged");
    }
    fx.sp_drag(62, 75, 10);
    assert_eq!(split(&fx), 75, "three fifths of 125");
    for (cols, want) in [(200, 120), (60, 33), (54, 27)] {
        fx.sp_sized(cols);
        assert_eq!(split(&fx), want, "three fifths of {cols}, 27 at least");
    }
    fx.sp_sized(53);
    assert_eq!(split(&fx), 26, "halves");
    fx.sp_drag(26, 30, 10);
    assert_eq!(split(&fx), 26, "no line to drag");
    fx.sp_sized(125);
    assert_eq!(split(&fx), 75, "the share as it was");
}

/// Two and three events in one pass, as a window's frame carries them: the press is where it was
/// made, not where the pointer is at the end of the pass, and the move before a release counts.
#[test]
fn m40_split_a_press_a_move_and_a_release_in_one_pass_are_each_read() {
    let mut fx = fixture();
    let moved = |x: u16| Event::PointerMoved(at(x, 10));
    fx.sp_pass(vec![moved(62), button(at(62, 10), true), moved(72)]);
    assert_eq!(split(&fx), 72, "a press and a move");
    fx.sp_pass(vec![moved(80), button(at(80, 10), false)]);
    assert_eq!(split(&fx), 80, "a move and the release");
    fx.sp_pass(vec![moved(40)]);
    assert_eq!(split(&fx), 80, "let go in that pass");
    fx.sp_pass(vec![
        moved(80),
        button(at(80, 10), true),
        moved(60),
        button(at(60, 10), false),
    ]);
    assert_eq!(split(&fx), 60, "a whole drag");
    fx.sp_pass(vec![moved(40)]);
    assert_eq!(split(&fx), 60, "let go in that pass");
}

/// Drags the line from `from` ten columns to the right and back, a pass an event: the split
/// follows and everything [`kept`] names is as it was in every one of them.
fn drags_and_keeps(fx: &mut Fx, from: u16, y: u16, what: &str) {
    let was = kept(fx);
    let line = split(fx);
    fx.sp_press(from, y);
    assert_eq!(kept(fx), was, "{what}: the press");
    for by in [10, 0] {
        fx.sp_move(from + by, y);
        assert_eq!(split(fx), line + by, "{what}: {by} columns");
        assert_eq!(kept(fx), was, "{what}: moved");
    }
    fx.sp_release(from, y);
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(kept(fx), was, "{what}: let go");
    assert_eq!(split(fx), line, "{what}: back");
}

/// The line is nobody's: dragged beside a preview, beside the tree, and beside a git panel that
/// has the keyboard or not — on either side of it — it moves no bar, no selection, no keyboard
/// and not the active side, and opens nothing.
#[test]
fn m40_split_a_drag_moves_nothing_but_the_line() {
    let mut fx = fixture();
    fx.select("notes.txt");
    fx.settle();
    let preview = view::Content::Preview(format!("{}/notes.txt", fx.root));
    fx.drv.until(&mut fx.b, 20, |b| {
        b.ready() && b.shown.as_ref().is_some_and(|s| s[1] == preview)
    });
    drags_and_keeps(&mut fx, 62, 10, "a preview on the right");
    let root = fx.root.clone();
    let _tree = with_tree(&mut fx, &root);
    open_tree(&mut fx, Modifiers::NONE);
    drags_and_keeps(&mut fx, 62, 10, "the tree on the left");

    let Some(git) = fixture::git() else {
        return;
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    assert!(!g.b().git.focus);
    drags_and_keeps(&mut g.fx, 62, 10, "a git panel on the right, unfocused");
    g.tab_into_git();
    g.bar_to("third");
    drags_and_keeps(&mut g.fx, 62, 10, "a git panel on the right, focused");
    // The right list active: the git panel on the left. Column 61 of the frames' top row is the
    // line's too, and the git panel's own cell.
    g.key(Key::Tab);
    g.fx.b.active = 1;
    let git_side = g.git();
    g.until("the git panel on the left", |b| {
        b.shown.as_ref().is_some_and(|s| s[0] == git_side)
    });
    g.settle();
    assert!(!g.b().git.focus);
    drags_and_keeps(&mut g.fx, 61, 1, "a git panel on the left");
}

/// Column `left - 1` is the left side's right border: on every row where that side's scroll bar
/// stands a press is not the line's, on every other it is — the list's, the tree's and the git
/// panel's, each with its own rows.
#[test]
fn m40_split_the_left_sides_border_is_the_line_but_for_its_scroll_bar() {
    // The rows of the bar in column 61, of the 40 the frames stand on (1 to 40 on screen).
    let each_row = |fx: &mut Fx, what: &str| -> usize {
        let p = chrome::PALETTE;
        let bar: Vec<bool> = {
            let (buf, _) = screen(fx);
            let ink = |c: egui::Color32| ratatui_core::style::Color::Rgb(c.r(), c.g(), c.b());
            (1..=40)
                .map(|y| [ink(p.track_back), ink(p.thumb)].contains(&buf[(61, y)].bg))
                .collect()
        };
        for (y, bar) in (1..=40).zip(&bar) {
            fx.sp_press(61, y);
            fx.sp_move(71, y);
            let want = if *bar { 62 } else { 72 };
            assert_eq!(
                split(fx),
                want,
                "{what}: row {y}, its scroll bar there: {bar}"
            );
            fx.sp_move(61, y);
            fx.sp_release(61, y);
            assert_eq!(split(fx), 62);
        }
        bar.iter().filter(|b| **b).count()
    };
    let mut fx = fixture();
    assert_eq!(each_row(&mut fx, "the list"), 36, "its head and its rows");
    let root = fx.root.clone();
    let _tree = with_tree(&mut fx, &root);
    open_tree(&mut fx, Modifiers::NONE);
    assert_eq!(each_row(&mut fx, "the tree"), 38, "every row inside");
    let Some(git) = fixture::git() else {
        return;
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    g.fx.b.active = 1;
    let git_side = g.git();
    g.until("the git panel on the left", |b| {
        b.shown.as_ref().is_some_and(|s| s[0] == git_side)
    });
    g.settle();
    let rows = each_row(&mut g.fx, "the git panel");
    assert!((1..40).contains(&rows), "{rows}");
}

/// What stands over the line covers it — a dialog's box and all its modal's room, the key help —
/// and the screens with one pane have none, on no row of either of its columns: a press there and
/// a move leave the split as it was. Each is left again, and the line is there.
#[test]
fn m40_split_a_dialog_the_help_the_viewer_and_the_wide_panel_cover_the_line() {
    let covered = |fx: &mut Fx, what: &str| {
        for y in [2, 20, 40] {
            fx.sp_drag(62, 80, y);
        }
        fx.drv.idle(&mut fx.b, 1);
        what.to_string()
    };
    let none = |fx: &Fx, what: &str| {
        let on = |x: u16, y: u16| split::on_line(&fx.drv.ctx, at(x, y));
        let still: Vec<u16> = (0..43).filter(|&y| on(61, y) || on(62, y)).collect();
        assert_eq!(still, [0; 0], "{what}: rows the line is still on");
    };
    let back = |fx: &mut Fx, what: String| {
        fx.settle();
        assert_eq!(split(fx), 62, "{what}: the split as it was");
        fx.sp_press(62, 10);
        fx.sp_move(70, 10);
        assert_eq!(split(fx), 70, "{what} gone: the line is there");
        fx.sp_move(62, 10);
        fx.sp_release(62, 10);
        assert_eq!(split(fx), 62);
    };
    let mut fx = fixture();
    fx.key(Key::F7);
    let what = covered(&mut fx, "the make-folder dialog");
    fx.key(Key::Escape);
    back(&mut fx, what);
    fx.key(Key::F1);
    let what = covered(&mut fx, "the key help");
    fx.key(Key::Escape);
    back(&mut fx, what);
    assert!(split::on_line(&fx.drv.ctx, at(62, 10)), "the control");
    fx.open("notes.txt");
    none(&fx, "the viewer");
    let what = covered(&mut fx, "the viewer");
    fx.key(Key::Escape);
    fx.settle();
    assert!(fx.b.viewer.is_none());
    back(&mut fx, what);

    let Some(git) = fixture::git() else {
        return;
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    g.tab_into_git();
    let shift = Modifiers::COMMAND | Modifiers::SHIFT;
    g.with(Key::G, shift);
    g.settle();
    assert_eq!(g.shown(), [g.git(), g.git()], "the panel over both sides");
    none(&g.fx, "the wide git panel");
    let what = covered(&mut g.fx, "the wide git panel");
    g.with(Key::G, shift);
    g.settle();
    back(&mut g.fx, what);
}

/// A drag ends with its button wherever the release goes: F1's help opened while it is held takes
/// the pointer, and once the help is gone a move with no button down moves no line.
#[test]
fn m40_split_the_help_opened_in_a_drag_ends_it() {
    let mut fx = fixture();
    fx.sp_press(62, 10);
    fx.sp_move(70, 10);
    assert_eq!(split(&fx), 70);
    fx.key(Key::F1);
    fx.sp_release(70, 10);
    fx.key(Key::Escape);
    fx.sp_move(40, 10);
    assert_eq!(split(&fx), 70);
}

/// A dialog or a menu opened by a key while the line is held ends the drag: the pointer moved on
/// with the button down moves no line under it, the release does nothing to it, and once it is
/// closed the line is where it was as it opened. One the key opens in the very pass of the press
/// ends it too.
#[test]
fn m40_split_a_dialog_or_a_menu_opened_in_a_drag_ends_it() {
    // `up`: what the key opened is on screen.
    let ends = |fx: &mut Fx, key: Key, up: fn(&Browser) -> bool, what: &str| {
        let line = split(fx);
        fx.sp_press(line, 10);
        fx.sp_move(line + 5, 10);
        fx.key(key);
        assert!(up(&fx.b), "{what}: up");
        fx.sp_move(line + 15, 10);
        fx.sp_release(line + 15, 10);
        fx.drv.idle(&mut fx.b, 1);
        assert!(up(&fx.b), "{what}: up after the release");
        fx.key(Key::Escape);
        fx.settle();
        assert!(!up(&fx.b), "{what}: closed");
        assert_eq!(split(fx), line + 5, "{what}: the line as it opened");
        fx.sp_move(line - 5, 10);
        assert_eq!(split(fx), line + 5, "{what}: no button down");
    };
    let mut fx = fixture();
    fx.select("notes.txt");
    fx.settle();
    let asks: fn(&Browser) -> bool = |b| b.ops.holds_keyboard();
    ends(&mut fx, Key::F7, asks, "F7's dialog");
    ends(&mut fx, Key::F5, asks, "F5's dialog");
    ends(&mut fx, Key::F8, asks, "F8's dialog");
    // F7 and the press in one pass.
    let line = split(&fx);
    let f7 = |pressed| Event::Key {
        key: Key::F7,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    fx.sp_move(line, 10);
    fx.sp_pass(vec![f7(true), f7(false), button(at(line, 10), true)]);
    assert!(asks(&fx.b), "F7 in the press's pass");
    fx.sp_move(line + 10, 10);
    fx.sp_release(line + 10, 10);
    fx.key(Key::Escape);
    fx.settle();
    assert_eq!(split(&fx), line, "F7 in the press's pass: no drag under it");

    let Some(git) = fixture::git() else {
        return;
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    g.tab_into_git();
    g.bar_to("third");
    let menu: fn(&Browser) -> bool = |b| (b.git.panels.iter()).any(|p| p.view.dialog_up());
    ends(&mut g.fx, Key::F10, menu, "the git panel's menu");
}

/// Another button's press ends a drag where it is; the wheel, a trackpad's momentum after the press,
/// does not. Both are passed on, and the next press on the line drags again.
#[test]
fn m40_split_another_button_ends_a_drag_and_the_wheel_does_not() {
    let mut fx = fixture();
    let other = |b: PointerButton| {
        move |pos: Pos2| Event::PointerButton {
            pos,
            button: b,
            pressed: true,
            modifiers: Modifiers::NONE,
        }
    };
    let wheel = |_: Pos2| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0.0, -1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    let (right, middle) = (
        other(PointerButton::Secondary),
        other(PointerButton::Middle),
    );
    type Made<'a> = &'a dyn Fn(Pos2) -> Event;
    let events: [(Made, &str, u16); 3] = [
        (&right, "the right button", 0),
        (&middle, "the middle button", 0),
        (&wheel, "the wheel", 10),
    ];
    for (event, what, goes_on) in events {
        let line = split(&fx);
        fx.sp_press(line, 10);
        fx.sp_move(line + 5, 10);
        let event = event(at(line + 5, 10));
        fx.sp_pass(vec![event.clone()]);
        let seen = fx.drv.ctx.input(|i| i.events.contains(&event));
        assert!(seen, "{what}: passed on");
        fx.sp_move(line + 15, 10);
        assert_eq!(split(&fx), line + 5 + goes_on, "{what}: the next move");
        fx.sp_release(line + 15, 10);
        assert_eq!(split(&fx), line + 5 + goes_on, "{what}: the release");
        fx.sp_move(line - 5, 10);
        assert_eq!(split(&fx), line + 5 + goes_on, "{what}: the drag is over");
    }
}

/// The window's focus lost while the line is held ends the drag: its release may never come.
#[test]
fn m40_split_the_focus_lost_ends_a_drag() {
    let mut fx = fixture();
    fx.sp_press(62, 10);
    fx.sp_move(70, 10);
    fx.sp_pass(vec![Event::WindowFocused(false)]);
    fx.sp_pass(vec![Event::WindowFocused(true)]);
    fx.sp_move(80, 10);
    assert_eq!(split(&fx), 70);
}

/// The backend switched while the line is held (F12: `gui::gestures_ended`, which the switch says
/// to the context it takes the screen from and gives it to): the release went to the other one,
/// and the drag is over.
#[test]
fn m40_split_a_switch_of_backends_ends_a_drag() {
    let mut fx = fixture();
    fx.sp_press(62, 10);
    fx.sp_move(70, 10);
    crate::gui::gestures_ended(&fx.drv.ctx);
    fx.sp_move(80, 10);
    assert_eq!(split(&fx), 70);
}

/// A press and its release where it was made are no drag, the window resized between them or not:
/// the line, no longer under the pointer, stays a split nobody dragged.
#[test]
fn m40_split_a_press_and_a_release_with_no_move_set_no_share() {
    let mut fx = fixture();
    fx.sp_press(62, 10);
    fx.drv.resize(1600.0, 700.0);
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(split(&fx), 100);
    // As a window says the release, and as a terminal does: the pointer first.
    fx.sp_pass(vec![
        Event::PointerMoved(at(62, 10)),
        button(at(62, 10), false),
    ]);
    fx.settle();
    assert_eq!(split(&fx), 100, "halves still");
    let line = fx.b.take_state(&fx.drv.ctx).line();
    assert!(!line.contains("split"), "{line}");
}

/// In a window the pointer over the line is the horizontal-resize cursor, and stays it while the
/// line is dragged, the pointer on the line or not; beside the line, on the scroll bar and under
/// a dialog it is not.
#[test]
fn m40_split_the_cursor_over_the_line_is_the_resize_cursor() {
    use egui::CursorIcon::{Default as Arrow, ResizeHorizontal};
    let mut fx = fixture();
    for (x, y, want) in [
        (62, 10, ResizeHorizontal),
        (62, 40, ResizeHorizontal),
        (61, 1, ResizeHorizontal),
        (61, 10, Arrow),
        (63, 10, Arrow),
        (62, 41, Arrow),
    ] {
        fx.sp_move(x, y);
        assert_eq!(fx.drv.cursor, want, "column {x}, row {y}");
    }
    fx.sp_press(62, 10);
    for x in [70, 10, 120] {
        fx.sp_move(x, 10);
        assert_eq!(fx.drv.cursor, ResizeHorizontal, "dragged to column {x}");
    }
    fx.sp_release(120, 10);
    fx.sp_move(110, 10);
    assert_eq!(fx.drv.cursor, Arrow, "let go");
    fx.key(Key::F7);
    fx.sp_move(98, 3);
    assert_eq!(fx.drv.cursor, Arrow, "a dialog over the line");
}

/// The cursor stays the drag's over a field too, which asks for its own: a name being renamed on
/// the right side under the pointer, the line dragged across it and past where it stops. The
/// field keeps its keyboard.
#[test]
fn m40_split_the_cursor_stays_the_drags_over_a_rename_field() {
    use egui::CursorIcon::{ResizeHorizontal, Text};
    let mut fx = fixture();
    fx.key(Key::Tab);
    fx.select("alpha");
    fx.key(Key::F2);
    assert_eq!(fx.b.ops.renaming(), Some("alpha"));
    // Rows on screen: the title, the frame, the heads, `..`, then it.
    fx.sp_move(66, 4);
    assert_eq!(fx.drv.cursor, Text, "the control: the field is there");
    fx.sp_press(62, 4);
    for x in [75, 105, 107] {
        fx.sp_move(x, 4);
        assert_eq!(fx.drv.cursor, ResizeHorizontal, "dragged to column {x}");
    }
    fx.sp_release(107, 4);
    fx.sp_move(107, 4);
    assert_eq!(fx.drv.cursor, Text, "let go");
    assert_eq!(fx.b.ops.renaming(), Some("alpha"), "still being renamed");
}

/// The editor's column (F4) has a line of its own, dragged the same way: 12 columns at least,
/// half the screen at most; the editor's caret, its text and the keyboard — the text's, the
/// column's — as they were; its share its own, beside the panels', and there at the next F4.
#[test]
fn m40_split_the_editors_column_is_dragged_by_its_line() {
    let mut fx = fixture();
    fx.sp_edit("main.rs");
    assert_eq!(split(&fx), 37, "30 % of 125");
    fx.key(Key::ArrowDown);
    let doc = |fx: &Fx| {
        let e = fx.b.editing.as_ref().expect("the editor is open");
        (e.view.editor().caret(), fx.b.editing_doc())
    };
    let was = doc(&fx);
    drags_and_keeps(&mut fx, 37, 10, "the keyboard in the text");
    // The column's border is the line's where no scroll bar stands: its corner.
    drags_and_keeps(&mut fx, 36, 1, "the text's, by the column's corner");
    fx.key(Key::F6);
    assert_eq!(
        fx.b.editing.as_ref().map(|e| e.focus),
        Some(editing::Focus::Column)
    );
    drags_and_keeps(&mut fx, 37, 10, "the keyboard in the column");
    fx.sp_press(37, 10);
    for (x, want) in [
        (12, 12),
        (11, 12),
        (0, 12),
        (62, 62),
        (63, 62),
        (120, 62),
        (50, 50),
    ] {
        fx.sp_move(x, 10);
        assert_eq!(split(&fx), want, "the pointer at column {x}");
    }
    fx.sp_release(50, 10);
    assert_eq!(doc(&fx), was, "the caret and the text");
    // A menu of the text's pulled down (F10 the menus' row, Enter the first) has the press.
    for key in [Key::F6, Key::F10, Key::Enter] {
        fx.key(key);
    }
    fx.sp_press(50, 10);
    fx.sp_move(40, 10);
    assert_eq!(split(&fx), 50, "a menu is down");
    // Esc up, Esc out of the row, F6 back to the column.
    for key in [Key::Escape, Key::Escape, Key::F6] {
        fx.key(key);
    }
    fx.sp_release(40, 10);
    assert_eq!(doc(&fx), was, "nothing of the menu's was chosen");
    fx.sp_sized(200);
    assert_eq!(split(&fx), 80, "two fifths of 200");
    fx.sp_sized(125);
    fx.sp_press(49, 10);
    fx.sp_move(20, 10);
    fx.sp_release(20, 10);
    assert_eq!(split(&fx), 50, "the column's scroll bar is not the line");
    // Out of the editor: the panels' own split, dragged apart from the column's.
    for _ in 0..2 {
        fx.key(Key::Escape);
    }
    fx.settle();
    assert!(fx.b.editing.is_none());
    assert_eq!(split(&fx), 62, "the panels' split is another");
    fx.sp_drag(62, 72, 10);
    fx.sp_edit("main.rs");
    assert_eq!(split(&fx), 50, "the column as it was dragged");
}

/// Both shares cross in the switch's state (10 §7.4) and come up on the other side; a browser
/// nobody dragged writes a line with neither in it, as before; a share of no columns, or of more
/// than there are, is refused.
#[test]
fn m40_split_both_shares_cross_in_the_switchs_state() {
    let mut fx = fixture();
    let line = |fx: &Fx| fx.b.take_state(&fx.drv.ctx).line();
    let before = line(&fx);
    assert!(!before.contains("split"), "{before}");
    fx.sp_drag(62, 75, 10);
    fx.sp_edit("main.rs");
    fx.sp_drag(37, 50, 10);
    fx.b.editing_drop(&fx.drv.ctx.clone());
    fx.drv.idle(&mut fx.b, 2);
    fx.settle();
    assert_eq!(split(&fx), 75);
    let state = switch_state::read(&line(&fx), "laptop").expect("its own line");
    // Another browser on the same folder, given it before its first pass, 200 columns wide.
    fx.drv = Driver::new(1600.0, 700.0);
    fx.b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect: local_connect(),
        label: None,
        destination: None,
        abs: fx.root.clone(),
        cache: fx.cache.clone(),
        state_dir: fx._tmp.path().join("state"),
        launch: Arc::new(|abs: &str, _: bool| Ok(format!("opened {abs}"))),
        git: None,
    });
    fx.b.give_state(state).expect("the state is this machine's");
    fx.settle();
    assert_eq!(split(&fx), 120, "three fifths of 200");
    fx.sp_edit("main.rs");
    assert_eq!(split(&fx), 80, "two fifths of 200");

    for bad in [r#"{"left":3,"of":0}"#, r#"{"left":9,"of":8}"#] {
        for which in ["sides", "column"] {
            let line = format!(
                r#"{{"v":5,"panels":[{{"folder":"/a"}},{{"folder":"/b"}}],"split":{{"{which}":{bad}}}}}"#
            );
            assert!(switch_state::read(&line, "laptop").is_err(), "{line}");
        }
    }
}

/// `SOPEN_KEYS`' `drag:DX/DY` presses at the middle of the window, which at halves is on the line's
/// column whatever the width, an even or an odd number of columns and the points left over: the
/// receipts' drag moves the line.
#[test]
fn m40_split_the_receipts_drag_step_moves_the_line() {
    for w in [1000.0, 1007.0, 1008.0, 1015.0, 1100.0] {
        let mut fx = fixture();
        fx.drv.resize(w, 700.0);
        fx.drv.idle(&mut fx.b, 2);
        fx.settle();
        let half = split(&fx);
        crate::gui::queue_drag(&fx.drv.ctx, Vec2::new(-160.0, 0.0));
        for _ in 0..crate::gui::DRAG_STEPS {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 700.0))),
                ..Default::default()
            };
            crate::gui::play_drag(&fx.drv.ctx, &mut raw);
            fx.sp_pass(raw.events);
        }
        assert_eq!(split(&fx), half - 20, "{w} points: twenty columns less");
        fx.sp_move(100, 10);
        assert_eq!(split(&fx), half - 20, "let go");
    }
}
