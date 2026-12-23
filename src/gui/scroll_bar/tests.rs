//! The shared scroll bar's own rules (10 §6), on a bare list: how far a drag takes a long one, what
//! ends it, what is no drag, and the sizes at which there is little or nothing to press. What it
//! does on each screen is that screen's tests' (`browser::tests::m40_bars` and beside it).

use super::*;
use crate::gui::testkit::Driver;
use crate::gui::Window;
use eframe::egui::{Modifiers, Vec2};

/// `len` rows beside a bar `height` rows tall in the window's first column, over a button that
/// takes every click egui sees.
struct List {
    len: usize,
    height: u16,
    top: usize,
    /// Its bar is drawn.
    shown: bool,
    clicks: usize,
}

impl List {
    fn max_top(&self) -> usize {
        self.len.saturating_sub(usize::from(self.height))
    }
}

impl Window for List {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let area = ui.max_rect();
        let under = ui.interact(area, Id::unique("under"), egui::Sense::click_and_drag());
        self.clicks += usize::from(under.is_pointer_button_down_on() || under.clicked());
        if self.shown {
            let bar = Cells::new(0, 0, 1, self.height);
            let (page, max) = (self.height.into(), self.max_top());
            let id = Id::unique("bar");
            self.top = rows(ui, &Grid::over(area), bar, id, page, self.top, max);
        }
    }

    fn ready(&self) -> bool {
        true
    }
}

struct Fx {
    drv: Driver,
    list: List,
}

fn fixture(len: usize, height: u16) -> Fx {
    let mut fx = Fx {
        drv: Driver::new(400.0, 640.0),
        list: List {
            len,
            height,
            top: 0,
            shown: true,
            clicks: 0,
        },
    };
    fx.drv.idle(&mut fx.list, 2);
    fx
}

/// The middle of row `y` of the bar.
fn at(y: u16) -> Pos2 {
    Pos2::new(4.0, f32::from(y) * CELL.y + CELL.y / 2.0)
}

fn button(button: PointerButton, pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Fx {
    fn pass(&mut self, events: Vec<Event>) -> usize {
        self.drv.frame(&mut self.list, events, Modifiers::NONE);
        self.list.top
    }

    fn press(&mut self, pos: Pos2) -> usize {
        self.pass(vec![
            Event::PointerMoved(pos),
            button(PointerButton::Primary, pos, true),
        ])
    }

    fn moved(&mut self, pos: Pos2) -> usize {
        self.pass(vec![Event::PointerMoved(pos)])
    }

    fn release(&mut self, pos: Pos2) -> usize {
        self.pass(vec![button(PointerButton::Primary, pos, false)])
    }
}

/// The thumb of a long list stands for thousands of rows: pressed anywhere on its cell it moves
/// none of them, and a point's move takes it a point's share, up and down alike; at either end of
/// the track the rows are at theirs, wherever on it the thumb was grabbed.
#[test]
fn a_long_lists_thumb_moves_from_where_it_was_pressed() {
    let mut fx = fixture(100_040, 40);
    fx.list.top = 12_345;
    let thumb = cells::thumb_row(40, Some(0.12345));
    // The pointer's place on the track, and the rows' from there: both ends exact.
    let place = |y: f32| f64::from(y - at(1).y) / (37.0 * f64::from(CELL.y));
    let rows = |from: f64, to: f64| match to < from {
        true => 0.12345 * to / from,
        false => 1.0 - (1.0 - 0.12345) * (1.0 - to) / (1.0 - from),
    };
    for dy in [-7.0, 0.0, 7.0] {
        let from = at(thumb) + Vec2::new(0.0, dy);
        assert_eq!(fx.press(from), 12_345, "pressed {dy} points off its middle");
        assert_eq!(fx.moved(from), 12_345, "no move");
        for by in [1.0, 5.0, -5.0, 0.0] {
            let to = from + Vec2::new(0.0, by);
            let want = (1e5 * rows(place(from.y), place(to.y))).round() as usize;
            assert_eq!(fx.moved(to), want, "{by} points");
            let far = 100_000.0 / (37.0 * 16.0) * 5.0;
            assert!((want as f64 - 12_345.0).abs() < 1.1 * far, "{by}: {want}");
        }
        for (y, want) in [(1, 0), (38, 100_000), (0, 0), (39, 100_000)] {
            assert_eq!(fx.moved(at(y)), want, "row {y}: the end of the track");
        }
        assert_eq!(fx.release(from), 12_345, "let go where it was pressed");
    }
    assert_eq!(fx.list.clicks, 0, "egui saw none of it");
}

/// On the track beside the thumb: a press let go within a click's distance is a page, whatever the
/// pointer did in between; further, it is a drag, and the thumb comes under the pointer.
#[test]
fn the_track_is_a_page_until_it_is_dragged() {
    let mut fx = fixture(410, 40);
    assert_eq!(fx.press(at(20)), 0, "a press alone");
    assert_eq!(fx.moved(at(20) + Vec2::new(30.0, 5.0)), 0, "not far");
    assert_eq!(fx.release(at(20)), 40, "a page");
    fx.press(at(20));
    let share = |y: u16| (f64::from(y - 1) / 37.0 * 370.0).round() as usize;
    assert_eq!(fx.moved(at(21)), share(21));
    assert_eq!(fx.moved(at(30)), share(30));
    assert_eq!(fx.release(at(30)), share(30));
    assert_eq!(fx.moved(at(10)), share(30), "let go");
    fx.press(at(35));
    assert_eq!(fx.release(at(35)), share(30) + 40);
    fx.press(at(2));
    assert_eq!(fx.release(at(2)), share(30), "towards the pointer");
}

/// An arrow pressed is a row once let go on it, and nothing where the pointer left it.
#[test]
fn an_arrow_let_go_elsewhere_does_nothing() {
    let mut fx = fixture(410, 40);
    assert_eq!(fx.press(at(39)), 0);
    assert_eq!(fx.moved(at(20)), 0, "an arrow is no thumb");
    assert_eq!(fx.release(at(20)), 0);
    fx.press(at(39));
    fx.moved(at(20));
    assert_eq!(fx.release(at(39)), 1);
}

/// What ends a drag where it is: another button, the focus lost, the bar not drawn for a pass, the
/// backend switched. The moves after it do nothing, and the release that comes at last is not
/// egui's either; the next press is a drag again.
#[test]
fn a_drag_ends_and_its_release_reaches_nothing() {
    type End = fn(&mut Fx);
    let ends: [(&str, End); 4] = [
        ("another button", |fx| {
            fx.pass(vec![button(PointerButton::Middle, at(20), true)]);
            fx.pass(vec![button(PointerButton::Middle, at(20), false)]);
            fx.list.clicks = 0;
        }),
        ("the focus lost", |fx| {
            fx.pass(vec![Event::WindowFocused(false)]);
        }),
        ("no bar", |fx| {
            fx.list.shown = false;
            fx.pass(vec![]);
            fx.list.shown = true;
            fx.pass(vec![]);
        }),
        ("a switch", |fx| super::super::gestures_ended(&fx.drv.ctx)),
    ];
    for (what, end) in ends {
        let mut fx = fixture(410, 40);
        fx.press(at(1));
        let there = fx.moved(at(20));
        assert_eq!(there, 190, "{what}: the control");
        end(&mut fx);
        assert_eq!(fx.moved(at(30)), there, "{what}: a move");
        assert_eq!(fx.release(at(30)), there, "{what}: the release");
        assert_eq!(fx.list.clicks, 0, "{what}: egui saw none of it");
        assert_eq!(fx.press(at(20)), there, "{what}: the next press");
        assert_eq!(fx.moved(at(1)), 0, "{what}: is a drag");
    }
}

/// The rows grow, or go, under the held thumb: the drag goes on from the row on screen.
#[test]
fn a_drag_goes_on_from_where_the_rows_are() {
    let mut fx = fixture(410, 40);
    fx.press(at(1));
    assert_eq!(fx.moved(at(38)), 370, "the end");
    fx.list.len = 780;
    assert_eq!(fx.moved(at(38)), 370, "a page of rows more: they stay");
    assert_eq!(
        fx.moved(at(37)),
        360,
        "a cell back is one of the 37 to the top"
    );
    fx.list.len = 140;
    assert_eq!(fx.moved(at(37)), 100, "fewer: the last of them");
    assert_eq!(fx.moved(at(0)), 0);
}

/// A bar with nothing to scroll does nothing, and takes its press all the same; the smallest one
/// that scrolls has one cell of track, and the thumb dragged a cell down is the end. Two cells and
/// fewer are no bar.
#[test]
fn a_bar_of_few_cells_or_few_rows() {
    let mut fx = fixture(40, 40);
    for y in [0, 1, 20, 39] {
        fx.press(at(y));
        fx.moved(at(30));
        assert_eq!(fx.release(at(y)), 0, "row {y}");
    }
    assert_eq!(fx.list.clicks, 0, "egui saw none of it");
    let mut fx = fixture(13, 3);
    fx.press(at(2));
    assert_eq!(fx.release(at(2)), 1);
    fx.press(at(1));
    assert_eq!(fx.moved(at(1)), 1);
    assert_eq!(fx.moved(at(3)), 10);
    assert_eq!(fx.moved(at(0)), 0);
    fx.release(at(0));
    for height in 0..3 {
        let mut fx = fixture(13, height);
        fx.press(at(height.max(1) - 1));
        assert_eq!(fx.release(at(height.max(1) - 1)), 0, "{height} rows");
        assert!(fx.list.clicks > 0, "{height} rows: the press is egui's");
    }
}
