//! M40-bars (10 §6): the scroll bars of the git panel's lists moved with the mouse — the graph's, a
//! history search's, the details pane's, the command log's, the Backups list's and the planner's —
//! by the rules of the browser's own (`browser::tests::m40_bars`): ↑ and ↓ a row, the track a page,
//! the thumb dragged from where it was pressed. Each is read off the panel's cells: which row is
//! the first, and that everything else on screen is as it was once the rows are back at their top.
//! And the graph's and the search's next page, asked for once the rows reach the last one loaded.

use super::tests::{fixture_view, Fx};
use super::tests_x4_lists::{backups_fx, entries, log_fx, many_groups};
use super::tests_x4_pane::{merge_details, with_pane};
use super::tests_x4_planner::{plain, with_planner};
use super::*;
use crate::git::graph::RowStream;
use crate::git::model::CommitRow;
use crate::gui::chrome::PALETTE;
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, Vec2};

/// The panel's cells as text, a row each, with each cell's background.
fn screen(fx: &Fx) -> Vec<Vec<cells::Seen>> {
    let grid = Grid::over(fx.host.rect);
    (cells::layers(&fx.drv.ctx).into_iter())
        .find(|l| l.buf.area == grid.all() && l.origin == grid.origin)
        .expect("the panel's cells")
        .seen()
}

/// A scroll bar on the panel's right border: its column, and the rows of its ↑ and its ↓.
#[derive(Debug, Clone, Copy)]
struct Bar {
    x: u16,
    up: u16,
    down: u16,
}

impl Bar {
    /// The `n`th from the top.
    fn of(fx: &Fx, n: usize) -> Bar {
        let seen = screen(fx);
        let x = seen[0].len() - 1;
        let row = |glyph: &str| {
            let mut at = (0..seen.len()).filter(|&y| seen[y][x].symbol == glyph);
            at.nth(n).unwrap_or_else(|| panic!("{glyph} {n}")) as u16
        };
        Bar {
            x: x as u16,
            up: row("↑"),
            down: row("↓"),
        }
    }

    fn thumb(self, fx: &Fx) -> u16 {
        let seen = screen(fx);
        (self.up..self.down)
            .find(|&y| seen[usize::from(y)][usize::from(self.x)].bg == Some(PALETTE.thumb))
            .expect("a thumb")
    }

    /// Its list's first row, as text.
    fn first(self, fx: &Fx) -> String {
        let row = &screen(fx)[usize::from(self.up)];
        row[1..row.len() - 1]
            .iter()
            .map(|c| c.symbol.as_str())
            .collect()
    }
}

fn at(fx: &Fx, x: u16, y: u16) -> Pos2 {
    Grid::over(fx.host.rect)
        .rect(Cells::new(x, y, 1, 1))
        .center()
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn pass(fx: &mut Fx, events: Vec<Event>) {
    fx.drv.frame(&mut fx.host, events, Modifiers::NONE);
}

/// The first row at each place, from the top down, read as the wheel scrolls there; the rows are
/// then back at the top.
fn places(fx: &mut Fx, bar: Bar) -> Vec<String> {
    let over = at(fx, 20, bar.up + 1);
    let turned = |rows: f32| {
        vec![
            Event::PointerMoved(over),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -rows * 16.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    let mut out = vec![bar.first(fx)];
    loop {
        pass(fx, turned(1.0));
        let row = bar.first(fx);
        if out.last() == Some(&row) {
            break;
        }
        assert!(!out.contains(&row), "two rows alike: {row}");
        out.push(row);
    }
    pass(fx, turned(-(out.len() as f32)));
    out
}

/// Every rule of the scroll bar `n`th from the top on the panel's border.
fn by_its_bar(fx: &mut Fx, n: usize, what: &str) {
    let bar = Bar::of(fx, n);
    let before = screen(fx);
    let rows = places(fx, bar);
    let Bar { x, up, down } = bar;
    let (max, page) = (rows.len() - 1, usize::from(down - up + 1));
    assert!(
        max > 2 * page,
        "{what}: {max} rows to scroll, {page} a page"
    );
    assert_eq!(screen(fx), before, "{what}: from the top");
    fx.take();
    let place = |fx: &Fx| {
        let first = bar.first(fx);
        rows.iter().position(|r| *r == first).expect("a row of it")
    };
    let share = |y: u16| {
        let room = f64::from(down - up - 2);
        (f64::from(y - up - 1) / room * max as f64).round() as usize
    };
    for (y, want) in [
        (down, 1),
        (down, 2),
        (up, 1),
        (up, 0),
        (down - 1, page),
        (down - 1, 2 * page),
        (up + 1, page),
        (up + 1, 0),
        (down, 1),
        (up + 1, 1),
    ] {
        let p = at(fx, x, y);
        fx.drv.click(&mut fx.host, p);
        assert_eq!(place(fx), want, "{what}: a click on row {y}");
    }
    let middle = (up + down) / 2;
    let moved = |fx: &Fx, x: u16, y: u16| Event::PointerMoved(at(fx, x, y));
    let events = vec![moved(fx, x, up + 1), button(at(fx, x, up + 1), true)];
    pass(fx, events);
    assert_eq!(
        place(fx),
        1,
        "{what}: the thumb grabbed with a row over the rows"
    );
    let events = vec![button(at(fx, x, up + 1), false)];
    pass(fx, events);
    let p = at(fx, x, up);
    fx.drv.click(&mut fx.host, p);
    let events = vec![moved(fx, x, up + 1), button(at(fx, x, up + 1), true)];
    pass(fx, events);
    for (to, y) in [(x, up + 3), (x, middle), (x - 9, middle), (x, down - 1)] {
        let events = vec![moved(fx, to, y)];
        pass(fx, events);
        assert_eq!(place(fx), share(y), "{what}: the thumb dragged to row {y}");
        assert_eq!(bar.thumb(fx), y, "{what}: under the pointer");
    }
    assert_eq!(place(fx), max, "{what}: the end");
    // The move and the release in one pass, over a row of the list, which is not clicked.
    let events = vec![moved(fx, x, middle), button(at(fx, x - 9, middle), false)];
    pass(fx, events);
    let events = vec![moved(fx, x, down - 1)];
    pass(fx, events);
    assert_eq!(place(fx), share(middle), "{what}: let go");
    let events = vec![
        moved(fx, x, middle),
        button(at(fx, x, middle), true),
        moved(fx, x - 9, up + 1),
        button(at(fx, x - 9, up + 1), false),
    ];
    pass(fx, events);
    fx.idle();
    assert_eq!(place(fx), 0, "{what}: a whole drag in one pass");
    assert_eq!(screen(fx), before, "{what}: nothing else changed");
    assert_eq!(fx.take(), [], "{what}: nothing was asked for");
}

/// `n` commits in a line, the newest first, from commit `from` on.
fn line(from: u32, to: u32) -> Vec<CommitRow> {
    let id = |k: u32| crate::git::model::Oid::parse(&format!("{k:040x}")).unwrap();
    (from..to)
        .map(|k| CommitRow {
            oid: id(k + 1),
            parents: vec![id(k + 2)],
            author_name: "Ann".into(),
            author_email: "ann@example.com".into(),
            author_time: super::tests::day(1),
            commit_time: super::tests::day(1),
            subject: format!("c{k}"),
        })
        .collect()
}

/// The graph of `n` commits, more of them to come, and the stream its next page is laid by.
fn long(n: u32) -> (Fx, RowStream) {
    let mut stream = RowStream::new(None, false, Vec::new(), true);
    let mut view = GitView::new("box:/srv/long");
    view.set_refs(Vec::new(), HeadRef::Unborn);
    view.set_rows(stream.page(line(0, n)), false, 0);
    view.set_paging(Paging::AllLoaded);
    (Fx::new(1000.0, 500.0, view), stream)
}

/// The history search's results over the graph, `n` found.
fn searched(n: u32) -> (Fx, SearchQuery) {
    let mut fx = Fx::new(1000.0, 500.0, fixture_view());
    let query = SearchQuery {
        message: "c".into(),
        ..Default::default()
    };
    fx.view_mut().search = Some(find::Results::new(query.clone()));
    let rows = line(0, n);
    fx.view_mut()
        .set_search_results(&query, rows, Paging::AllLoaded);
    fx.idle();
    (fx, query)
}

#[test]
fn m40_bars_the_graphs() {
    by_its_bar(&mut long(200).0, 0, "the graph");
}

#[test]
fn m40_bars_a_history_searchs() {
    by_its_bar(&mut searched(200).0, 0, "a search's results");
}

/// The details pane's, under the graph's: the pane keeps its bar and its keyboard.
#[test]
fn m40_bars_the_details_panes() {
    let message: String = (0..120).map(|k| format!("line {k:03}\n")).collect();
    let mut fx = with_pane(1000.0, 800.0, merge_details(&message));
    fx.press(Key::Home);
    by_its_bar(&mut fx, 1, "the details pane");
    assert!(fx.view().pane.as_ref().is_some_and(|p| p.keyboard));
}

#[test]
fn m40_bars_the_logs() {
    let mut fx = log_fx(1000.0, 400.0, entries(120));
    by_its_bar(&mut fx, 0, "the command log");
}

#[test]
fn m40_bars_the_backups_lists() {
    let mut fx = backups_fx(1000.0, 400.0, many_groups(60));
    by_its_bar(&mut fx, 0, "the Backups list");
}

/// The planner's, while it has the keyboard and while it has not.
#[test]
fn m40_bars_the_planners() {
    for active in [true, false] {
        let mut fx = with_planner(1000.0, 400.0, plain(120));
        fx.host.active = active;
        fx.idle();
        by_its_bar(&mut fx, 0, "the planner");
    }
}

/// 03 §4.5: more is asked for once when the rows on screen reach the last one loaded, wherever the
/// bar is, as when the bar comes near it. The thumb held at the end asks for one page, not for all
/// of them: when it lands the rows stay where they are, the thumb goes up the track, and the drag
/// goes on from there.
#[test]
fn m40_bars_the_graphs_thumb_at_the_end_asks_for_the_next_page_once() {
    let (mut fx, mut stream) = long(200);
    fx.view_mut().set_paging(Paging::More(300));
    fx.idle();
    fx.take();
    let bar = Bar::of(&fx, 0);
    let press = vec![
        Event::PointerMoved(at(&fx, bar.x, bar.up + 1)),
        button(at(&fx, bar.x, bar.up + 1), true),
        Event::PointerMoved(at(&fx, bar.x, bar.down - 3)),
    ];
    pass(&mut fx, press);
    assert_eq!(fx.take(), [], "not at the end");
    let end = vec![Event::PointerMoved(at(&fx, bar.x, bar.down - 1))];
    pass(&mut fx, end);
    let shown = fx.view().on_screen();
    assert_eq!(shown.end, 200);
    assert_eq!(fx.take(), [GitAction::MoreRows]);
    for _ in 0..3 {
        fx.idle();
    }
    assert_eq!(fx.take(), [], "asked once");
    fx.view_mut().append_rows(stream.page(line(200, 500)));
    fx.view_mut().set_paging(Paging::More(100));
    for _ in 0..3 {
        fx.idle();
    }
    assert_eq!(fx.view().on_screen(), shown, "the rows stay");
    assert_eq!(fx.take(), [], "held still, no more is asked for");
    let thumb = bar.thumb(&fx);
    assert!(thumb < bar.down - 5, "the thumb is up the track: {thumb}");
    let on = vec![Event::PointerMoved(at(&fx, bar.x, bar.down))];
    pass(&mut fx, on);
    let max = 500 - shown.len();
    let row = max as f64 / f64::from(bar.down - bar.up - 2);
    let want = (shown.start as f64 + row).round() as usize;
    assert_eq!(fx.view().on_screen().start, want, "a cell on from there");
    assert_eq!(fx.view().bar_place().0, 0, "the bar stays");
}

/// The same of a history search's results.
#[test]
fn m40_bars_a_searchs_thumb_at_the_end_asks_for_its_next_page() {
    let (mut fx, query) = searched(200);
    fx.view_mut()
        .set_search_results(&query, line(0, 200), Paging::More(300));
    fx.idle();
    fx.take();
    let bar = Bar::of(&fx, 0);
    let (from, to) = (at(&fx, bar.x, bar.up + 1), at(&fx, bar.x, bar.down - 1));
    fx.drv.drag(&mut fx.host, PointerButton::Primary, from, to);
    fx.idle();
    assert_eq!(fx.take(), [GitAction::MoreResults]);
}
