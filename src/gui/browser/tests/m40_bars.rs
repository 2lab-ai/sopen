//! M40-bars (10 §6): the scroll bars of the browser's own screens moved with the mouse — the two
//! lists, the tree, a git panel's, the editor's — each by the same rules: ↑ and ↓ a row, the track
//! a page towards the pointer, the thumb dragged from where it was pressed, the rows following in
//! the pass each move comes in. Nothing else moves ([`still`]). The bars are found on the screen as
//! a terminal lays it, and the events are raw passes of the test's own (`m40_split`'s helpers). The
//! other lists of the git panel are `git_panel::tests_m40_bars`'; a terminal's bytes
//! `term::tests::bars`'.

use super::m40_split::{at, button, screen, split, still};
use super::s2::{small, Gx};
use super::s5::{open_tree, with_tree};
use super::*;
use crate::git::history::fixture;

/// A scroll bar on the screen: its column, and the rows of its ↑ and its ↓.
#[derive(Debug, Clone, Copy)]
struct Bar {
    x: u16,
    up: u16,
    down: u16,
}

impl Bar {
    /// The bar in column `x`.
    fn of(fx: &Fx, x: u16) -> Bar {
        let (buf, _) = screen(fx);
        let row = |glyph: &str| (1..buf.area.height).find(|&y| buf[(x, y)].symbol() == glyph);
        match (row("↑"), row("↓")) {
            (Some(up), Some(down)) => Bar { x, up, down },
            other => panic!("no scroll bar in column {x}: {other:?}"),
        }
    }

    /// The row its thumb stands on.
    fn thumb(self, fx: &Fx) -> u16 {
        let (buf, _) = screen(fx);
        let c = chrome::PALETTE.thumb;
        let ink = ratatui_core::style::Color::Rgb(c.r(), c.g(), c.b());
        (self.up..self.down)
            .find(|&y| buf[(self.x, y)].bg == ink)
            .expect("a thumb")
    }

    /// The first row on screen once the thumb, pressed on the track's first cell with the rows at
    /// their top, is dragged to row `y`: that share of `max`.
    fn share(self, y: u16, max: usize) -> usize {
        let room = f64::from(self.down - self.up - 2);
        (f64::from(y - self.up - 1) / room * max as f64).round() as usize
    }
}

/// Every rule of a scroll bar on `bar`'s, from the top and back there: `top` is the first row on
/// screen, `max` its last place, `page` what a click on the track moves by.
fn by_its_bar(
    fx: &mut Fx,
    bar: Bar,
    (max, page): (usize, usize),
    top: fn(&Browser) -> usize,
    what: &str,
) {
    let Bar { x, up, down } = bar;
    let was = still(fx);
    macro_rules! at_is {
        ($want:expr, $said:expr) => {
            assert_eq!(top(&fx.b), $want, "{what}: {}", $said);
            assert_eq!(still(fx), was, "{what}: {}", $said);
        };
    }
    assert!(max > 2 * page, "{what}: {max} rows to scroll");
    at_is!(0, "from the top");
    for (y, want) in [(down, 1), (down, 2), (up, 1), (up, 0), (up, 0)] {
        fx.drv.click(&mut fx.b, at(x, y));
        at_is!(want, "an arrow");
    }
    for (y, want) in [(down - 1, page), (down - 1, 2 * page), (up + 1, page)] {
        fx.drv.click(&mut fx.b, at(x, y));
        at_is!(want, "the track");
    }
    fx.drv.click(&mut fx.b, at(x, up + 1));
    fx.drv.click(&mut fx.b, at(x, down));
    at_is!(1, "a page back, a row on");
    // The thumb takes a row far less than its cell: grabbed, it stays where it is.
    assert_eq!(bar.thumb(fx), up + 1, "{what}: still on its first cell");
    fx.sp_press(x, up + 1);
    at_is!(1, "the thumb pressed");
    fx.sp_release(x, up + 1);
    at_is!(1, "and let go");
    fx.drv.click(&mut fx.b, at(x, up));
    // Dragged live, a pass a move; its column left on the way; past either end it stops there.
    fx.sp_press(x, up + 1);
    let middle = (up + down) / 2;
    for (to, y) in [(x, up + 4), (x, middle), (x - 9, middle), (x, down - 1)] {
        fx.sp_move(to, y);
        at_is!(bar.share(y, max), "the thumb dragged");
        assert_eq!(bar.thumb(fx), y, "{what}: the thumb is under the pointer");
    }
    at_is!(max, "the thumb at the track's end");
    for (y, want) in [(down + 1, max), (0, 0), (down - 1, max)] {
        fx.sp_move(x, y);
        at_is!(want, "past the track");
    }
    fx.sp_release(x, down - 1);
    fx.sp_move(x, up + 1);
    at_is!(max, "let go");
    // Two events and more in one pass: each read where it was made. The pointer ends on a row of
    // the list, which takes neither the press nor the release.
    let on_rows = at(x - 9, middle);
    let moved = |y| Event::PointerMoved(at(x, y));
    fx.sp_pass(vec![
        moved(down - 1),
        button(at(x, down - 1), true),
        Event::PointerMoved(on_rows),
    ]);
    at_is!(bar.share(middle, max), "a press and a move in one pass");
    fx.sp_pass(vec![moved(down - 1), moved(middle), button(on_rows, false)]);
    at_is!(bar.share(middle, max), "a move and the release in one pass");
    fx.sp_pass(vec![moved(up + 1)]);
    at_is!(bar.share(middle, max), "let go in that pass");
    fx.sp_pass(vec![
        moved(middle),
        button(at(x, middle), true),
        moved(up + 1),
        button(at(x, up + 1), false),
    ]);
    at_is!(0, "a whole drag in one pass");
    let press = |on| button(at(x, down), on);
    fx.sp_pass(vec![
        moved(down),
        press(true),
        press(false),
        press(true),
        press(false),
    ]);
    at_is!(2, "two clicks in one pass");
    for _ in 0..2 {
        fx.drv.click(&mut fx.b, at(x, up));
    }
    fx.drv.idle(&mut fx.b, 2);
    at_is!(0, "back at the top");
}

impl Fx {
    /// A whole drag down column `x` from row `from` to row `to`, a pass an event.
    fn sp_drag_down(&mut self, x: u16, from: u16, to: u16) {
        self.sp_press(x, from);
        self.sp_move(x, to);
        self.sp_release(x, to);
    }
}

/// The browser on a folder of `n` more files, both lists on it.
fn many(n: usize) -> Fx {
    let mut fx = fixture();
    for k in 0..n {
        std::fs::write(format!("{}/w{k:03}.txt", fx.root), "x\n").unwrap();
    }
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    assert!(fx.b.panels.iter().all(|p| p.entries.len() > n));
    fx
}

/// The rows a list of [`many`] shows, and its last place.
fn of_list(fx: &Fx, i: usize) -> (usize, usize) {
    let page = fx.b.visible;
    (fx.b.panels[i].entries.len() - page, page)
}

/// The left list's bar stands in the column beside the line between the panels: there it scrolls
/// the rows and the line stays; on the same column off its rows the press is the line's.
#[test]
fn m40_bars_the_left_lists_bar_scrolls_it_and_the_line_beside_it_stays() {
    let mut fx = many(200);
    let bar = Bar::of(&fx, 61);
    assert_eq!((split(&fx), bar.up, bar.down), (62, 2, 37));
    let sizes = of_list(&fx, 0);
    by_its_bar(&mut fx, bar, sizes, |b| b.panels[0].top, "the left list");
    assert_eq!(split(&fx), 62, "the line");
    fx.sp_drag(61, 71, 39);
    assert_eq!((split(&fx), fx.b.panels[0].top), (72, 0), "under the bar");
}

/// The other list's bar scrolls that list and leaves the active one active (F9's two lists, and
/// the frozen one beside the tree).
#[test]
fn m40_bars_the_other_lists_bar_scrolls_it_and_does_not_make_it_active() {
    let mut fx = many(200);
    fx.key(Key::F9);
    fx.settle();
    let sizes = of_list(&fx, 1);
    let bar = Bar::of(&fx, 124);
    by_its_bar(&mut fx, bar, sizes, |b| b.panels[1].top, "the right list");
    assert_eq!((fx.b.active, fx.b.panels[0].top), (0, 0));
}

/// The window made taller and put back, by no pointer: each list shows the rows it did, its bar's
/// row among them — the last page's rows stay at the top of a taller window, and only the pointer on
/// the scroll bar moves them, from the last place there.
#[test]
fn m40_bars_a_window_grown_and_back_leaves_the_lists_where_they_were() {
    for dual in [false, true] {
        let mut fx = many(120);
        if dual {
            fx.key(Key::F9);
            fx.settle();
            fx.key(Key::Tab);
            fx.key(Key::End);
            fx.key(Key::Tab);
        }
        fx.key(Key::End);
        let lists = if dual { 2 } else { 1 };
        let tops = |fx: &Fx| fx.b.panels.each_ref().map(|p| p.top);
        let (was, page) = (tops(&fx), fx.b.visible);
        assert!(was[..lists].iter().all(|&top| top > 60), "{was:?}");
        fx.drv.resize(1000.0, 1100.0);
        fx.drv.idle(&mut fx.b, 3);
        assert!(fx.b.visible > page + 20, "taller");
        assert_eq!(tops(&fx), was, "dual {dual}: taller");
        fx.drv.resize(1000.0, 700.0);
        fx.drv.idle(&mut fx.b, 3);
        assert_eq!(tops(&fx), was, "dual {dual}: as it was again");
        for p in &fx.b.panels[..lists] {
            let shown = p.top..p.top + fx.b.visible;
            assert!(shown.contains(&p.highlight), "dual {dual}: {shown:?}");
        }
        fx.drv.resize(1000.0, 1100.0);
        fx.drv.idle(&mut fx.b, 3);
        let (max, _) = of_list(&fx, 0);
        let bar = Bar::of(&fx, 61);
        fx.drv.click(&mut fx.b, at(bar.x, bar.up));
        assert_eq!(fx.b.panels[0].top, max - 1, "dual {dual}: a row back");
    }
}

/// The tree's bar scrolls its rows, and the tree's model hears of the rows on screen each time (it
/// sizes those, 05 §5); the list beside the tree is scrolled by its own.
#[test]
fn m40_bars_the_trees_bar_scrolls_it_and_its_model_hears() {
    let mut fx = fixture();
    for k in 0..150 {
        std::fs::create_dir(format!("{}/w{k:03}", fx.root)).unwrap();
    }
    let root = fx.root.clone();
    let _tree = with_tree(&mut fx, &root);
    open_tree(&mut fx, Modifiers::NONE);
    fx.key(Key::Home);
    fn top(b: &Browser) -> usize {
        let t = b.tree.as_ref().expect("the tree");
        assert_eq!(t.told.map(|t| t.0), Some(t.view.top), "the model was told");
        t.view.top
    }
    let bar = Bar::of(&fx, 61);
    let view = &fx.b.tree.as_ref().unwrap().view;
    let sizes = (view.rows.len() - view.height(), view.height());
    by_its_bar(&mut fx, bar, sizes, top, "the tree");
}

/// A git panel's bar gives it no keyboard, as the wheel gives it none, where a press anywhere else
/// on its side does.
#[test]
fn m40_bars_a_git_panels_bar_leaves_the_keyboard_in_the_list() {
    let Some(git) = fixture::git() else {
        return;
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    let bar = Bar::of(&g.fx, 124);
    let was = still(&g.fx);
    for y in [bar.up, bar.up + 1, bar.down - 1, bar.down] {
        g.fx.drv.click(&mut g.fx.b, at(bar.x, y));
        assert_eq!(still(&g.fx), was, "row {y} of its bar");
    }
    g.fx.drv.click(&mut g.fx.b, at(bar.x - 9, bar.down));
    assert!(g.b().git.focus, "the control: a press beside it");
}

/// What stands over a bar has the press — a dialog and all of its modal's room, the key help — and
/// ends a drag under way: the thumb follows the pointer no more, nor once it is gone.
#[test]
fn m40_bars_a_dialog_and_the_help_cover_the_bar_and_end_its_drag() {
    let mut fx = many(200);
    let bar = Bar::of(&fx, 61);
    for (key, what) in [(Key::F7, "the make-folder dialog"), (Key::F1, "the help")] {
        fx.sp_press(61, bar.up + 1);
        fx.sp_move(61, bar.up + 5);
        let top = fx.b.panels[0].top;
        assert!(top > 0, "{what}: the control");
        fx.key(key);
        fx.sp_move(61, bar.down - 1);
        fx.sp_release(61, bar.down - 1);
        fx.sp_drag_down(61, bar.up + 5, bar.down - 1);
        assert_eq!(fx.b.panels[0].top, top, "{what}: over it");
        fx.key(Key::Escape);
        fx.settle();
        fx.sp_move(61, bar.down - 1);
        assert_eq!(fx.b.panels[0].top, top, "{what}: gone");
        fx.sp_drag(61, 61, bar.up);
        assert_eq!(fx.b.panels[0].top, top - 1, "{what} gone: the bar is there");
        fx.key(Key::Home);
        fx.drv.wheel(&mut fx.b, at(20, 10), 200.0);
        assert_eq!(fx.b.panels[0].top, 0);
    }
}

/// The wheel turned with the thumb held — a trackpad's momentum after the press — scrolls the
/// rows, and the thumb goes on from there.
#[test]
fn m40_bars_the_thumb_goes_on_from_where_the_wheel_took_the_rows() {
    let mut fx = many(200);
    let (max, _) = of_list(&fx, 0);
    let bar = Bar::of(&fx, 61);
    fx.sp_press(61, bar.up + 1);
    fx.sp_move(61, bar.up + 11);
    let held = fx.b.panels[0].top;
    assert_eq!(held, bar.share(bar.up + 11, max));
    fx.drv.wheel(&mut fx.b, at(61, bar.up + 11), -10.0);
    assert_eq!(fx.b.panels[0].top, held + 30, "the wheel");
    fx.sp_move(61, bar.up + 12);
    // A cell of the 23 left of the track is as much of the rows left.
    let left = (max - held - 30) as f64;
    let on = held + 30 + (left / f64::from(bar.down - bar.up - 12)).round() as usize;
    assert_eq!(fx.b.panels[0].top, on, "a cell on from there");
    fx.sp_release(61, bar.up + 12);
}

/// The editor's bar scrolls its lines: the caret, the selection and the text stay, and so does the
/// keyboard, in the text and in the column alike. The column's list beside it has its own.
#[test]
fn m40_bars_the_editors_bar_moves_no_caret_and_selects_nothing() {
    let mut fx = many(200);
    let lines: String = (0..400).map(|k| format!("line {k}\n")).collect();
    std::fs::write(format!("{}/notes.txt", fx.root), lines).unwrap();
    fx.sp_edit("notes.txt");
    fx.key(Key::ArrowDown);
    fx.drv.key(&mut fx.b, Key::ArrowDown, Modifiers::SHIFT);
    let doc = fx.b.editing_doc();
    fn top(b: &Browser) -> usize {
        b.editing.as_ref().expect("the editor").view.top() as usize
    }
    fn column(b: &Browser) -> usize {
        b.panels[b.active].top
    }
    for focus in [editing::Focus::Text, editing::Focus::Column] {
        assert_eq!(fx.b.editing.as_ref().map(|e| e.focus), Some(focus));
        let bar = Bar::of(&fx, 124);
        let page = usize::from(bar.down - bar.up + 1);
        // (The text's last line is empty, after its last ending.)
        by_its_bar(&mut fx, bar, (401 - page, page), top, "the editor");
        let bar = Bar::of(&fx, 36);
        fx.drv.wheel(&mut fx.b, at(20, 10), 200.0);
        let sizes = of_list(&fx, 0);
        by_its_bar(&mut fx, bar, sizes, column, "the column's list");
        fx.key(Key::F6);
    }
    assert_eq!(fx.b.editing_doc(), doc, "the text");
    assert_eq!(split(&fx), 37, "the line beside the column");
}

/// The other side's preview — a text's, a binary's — is scrolled by its bar and by nothing else:
/// the list keeps its bar and the keyboard, no edit is made and none can be, and the preview goes
/// as it came, nothing asked, once the list's bar moves on.
#[test]
fn m40_bars_a_previews_bar_moves_its_rows_and_the_list_keeps_everything() {
    let mut fx = fixture();
    let lines: String = (0..2_000).map(|k| format!("line {k:05}\n")).collect();
    std::fs::write(format!("{}/notes.txt", fx.root), lines).unwrap();
    let bytes: Vec<u8> = (0..=255u8).cycle().take(64 << 10).collect();
    std::fs::write(format!("{}/data.bin", fx.root), bytes).unwrap();
    for name in ["notes.txt", "data.bin"] {
        fx.select(name);
        let shown = view::Content::Preview(format!("{}/{name}", fx.root));
        fx.drv.until(&mut fx.b, 20, |b| {
            b.ready() && b.shown.as_ref().is_some_and(|s| s[1] == shown)
        });
        fx.drv.idle(&mut fx.b, 2);
        let bar = Bar::of(&fx, 123);
        // The preview's own frame inside the side's: its first row, beside its bar.
        let first = |fx: &Fx| {
            let row = cells::row_text(&screen(fx).0, bar.up).0;
            row.chars().skip(64).take(40).collect::<String>()
        };
        let was = still(&fx);
        let top = first(&fx);
        let Bar { x, up, down } = bar;
        let mut seen = vec![top.clone()];
        let mut next = |fx: &Fx, what: &str| {
            assert_eq!(still(fx), was, "{name}: {what}");
            let row = first(fx);
            assert!(!seen.contains(&row), "{name}: {what}: {row}");
            seen.push(row);
        };
        fx.drv.click(&mut fx.b, at(x, down));
        next(&fx, "a row on");
        fx.sp_press(x, up + 1);
        for y in [up + 5, (up + down) / 2, down - 1] {
            fx.sp_move(x, y);
            next(&fx, "the thumb dragged");
            assert_eq!(bar.thumb(&fx), y, "{name}: under the pointer");
        }
        fx.sp_move(x, up);
        fx.sp_release(x, up);
        fx.drv.idle(&mut fx.b, 2);
        assert_eq!((first(&fx), still(&fx)), (top.clone(), was.clone()));
        // Nothing else of it takes the mouse.
        fx.drv.click(&mut fx.b, at(x - 9, down - 3));
        fx.drv.wheel(&mut fx.b, at(x - 9, down - 3), -5.0);
        fx.drv.drag(
            &mut fx.b,
            PointerButton::Primary,
            at(x - 9, 9),
            at(x - 9, 20),
        );
        assert_eq!((first(&fx), still(&fx)), (top, was), "{name}: elsewhere");
        fx.sp_drag_down(x, up + 1, down - 1);
        fx.key(Key::Home);
        fx.settle();
        assert_eq!(fx.current(), "..", "{name}: the list went on at once");
    }
    assert!(fx.b.close_requested(), "nothing is unsaved");
}
