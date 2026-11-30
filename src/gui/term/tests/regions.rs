//! X6-regions (10 §3–§4, §8): what a terminal shows of a screen's regions — a cell rect a screen
//! shows pixels in, a picture, a video's frame or a page. A page's view 1 is §8's one-row
//! hand-off, its first row the line and the rest of it blank, never a box inside the page
//! viewer's frame; through the backend's bytes in the strict VT model.

use super::*;
use crate::gui::web::fake::FakeEngine;

/// §8's one-row hand-off, as 10 §8 and 09 §8 word it.
const LINE: &str = "the page is drawn in the window — F12";
const INDEX: &str = "<!doctype html>\n<html><body><h1>Index</h1></body></html>\n";

/// The browser in a 100×30 terminal with `index.html` (and the fixture's files), this thread's
/// engine the fake; the keys that open it — `..`, three folders, then it: Enter opens it on its
/// source (VM-8), `1` its page view.
fn a_page_on_view_1() -> (Fx, FakeEngine, Vec<CEvent>) {
    let fake = FakeEngine::native();
    fake.install();
    let fx = fixture_with(0, &["index.html"]);
    std::fs::write(std::path::Path::new(&fx.root).join("index.html"), INDEX).unwrap();
    let mut events: Vec<CEvent> = (0..4).map(|_| plain(KeyCode::Down)).collect();
    events.extend([plain(KeyCode::Enter), plain(KeyCode::Char('1'))]);
    (fx, fake, events)
}

/// `1` is the page view, whose page is §8's one-row hand-off: the page's region (its cells on the
/// screen, from the backend's last pass, the page view's) has `the page is drawn in the window — F12` on its first
/// row from its first cell — right under the bar with the document's path — and every other cell
/// of it is blank to the frame's foot; no box saying `F12 shows it in the window` anywhere. No
/// engine is asked.
#[test]
fn x6_a_pages_view_1_in_the_terminal_is_the_one_row_hand_off() {
    let (fx, fake, events) = a_page_on_view_1();
    let (mut b, tape, bytes) = backend(&fx, 100, 30, false);
    // Ended by a signal once the keys are played, so its last pass is the page view's.
    tape.0.borrow_mut().stop = Some(libc::SIGTERM);
    assert_eq!(play(&mut b, &tape, &fx, events), End::Signal(libc::SIGTERM));
    assert_eq!(fake.views(), 0, "no engine asked in a terminal");
    let vt = bytes.vt(100, 30);
    let text = vt.text();
    assert!(!text.contains(HAND_OFF), "no hand-off box:\n{text}");
    let regions = cells::regions(&b.ctx);
    assert_eq!(regions.len(), 1, "the page's region: {regions:?}");
    let (ox, oy) = cell_at(regions[0].origin);
    let r = regions[0].cells;
    let (x, top) = (ox as u16 + r.x, oy as u16 + r.y);
    let (end, foot) = (x + r.width, top + r.height);
    assert!(r.height > 2 && r.width > 40, "{r:?}");
    let width = cells::width(LINE) as u16;
    assert_eq!(
        vt.part(top, x, x + width),
        LINE,
        "on the region's first row, from its first cell:\n{text}"
    );
    assert!(vt.part(top, x + width, end).trim().is_empty(), "{text}");
    for y in top + 1..foot {
        assert!(
            vt.part(y, x, end).trim().is_empty(),
            "row {y} of the page blank:\n{text}"
        );
    }
    let said = (0..vt.rows).filter(|&y| vt.row(y).contains(LINE)).count();
    assert_eq!(said, 1, "one row says it:\n{text}");
    // Right under the bar, which says the document; the frame's line and foot around the page.
    let bar = vt.row(top - 1);
    assert!(
        bar.contains("index.html") && bar.contains("scripts off"),
        "the bar above it: {bar:?}\n{text}"
    );
    assert!(vt.row(top - 2).contains("Page Viewer"), "{text}");
    assert_eq!(
        (
            vt.cell(x - 1, top).symbol.as_str(),
            vt.cell(end, top).symbol.as_str()
        ),
        ("│", "│")
    );
    assert_eq!(
        vt.cell(x - 1, foot).symbol,
        "└",
        "the frame's foot under it:\n{text}"
    );
}

/// A click where the page's one-row hand-off shows is the switch, as a click on a hand-off box
/// is — on its line and on its blank rows; a click on the bar above it is not.
#[test]
fn x6_a_click_on_a_pages_hand_off_is_the_switch() {
    let (fx, _fake, mut events) = a_page_on_view_1();
    let (mut b, tape, bytes) = backend(&fx, 100, 30, false);
    // The bar (row 2), then the line (row 3) and a blank row of the page (row 15).
    events.extend(click(50, 2));
    events.extend(click(10, 3));
    events.extend(click(50, 15));
    events.push(ctrl_q());
    tape.0.borrow_mut().events.extend(events);
    let asked = Rc::new(RefCell::new(0));
    let count = asked.clone();
    let mut switch = |_: &mut Backend<Tape, Bytes>| -> io::Result<Option<String>> {
        *count.borrow_mut() += 1;
        Ok(None)
    };
    let mut win = Shared(fx.b.clone());
    assert_eq!(b.run(&mut win, &mut switch).unwrap(), End::Closed);
    let text = bytes.vt(100, 30).text();
    assert!(
        text.lines().nth(3).is_some_and(|row| row.contains(LINE)),
        "{text}"
    );
    assert!(
        text.lines()
            .nth(2)
            .is_some_and(|row| row.contains("scripts off")),
        "{text}"
    );
    assert_eq!(
        *asked.borrow(),
        2,
        "the line and the blank row, not the bar:\n{text}"
    );
}

/// A test-only screen: a frame over its grid, filled as `cells::frame` fills it, whose inside is
/// a region of `kind` declared after the frame's paint; `over`: a dialog in cells at those cells
/// of the grid, painted with a painter of its own above the screen's layer.
struct Regioned {
    kind: cells::Kind,
    over: Option<Cells>,
}

impl Window for Regioned {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let p = chrome::PALETTE;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let grid = cells::Grid::over(ui.max_rect());
                let mut buf = Buffer::empty(grid.all());
                let inside = cells::frame(&mut buf, grid.all(), "Image Viewer", false);
                cells::paint(ui.painter(), grid.origin, &buf, None);
                cells::region(ui.painter(), grid.origin, inside, self.kind);
            });
        if let Some(r) = self.over {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("x6-over"));
            let painter = ui.ctx().layer_painter(layer);
            let mut buf = Buffer::empty(r);
            cells::fill(&mut buf, r, Pen::new(p.text, p.dialog_back));
            cells::put(
                &mut buf,
                r.x + 1,
                r.y + 1,
                "a dialog",
                8,
                Pen::new(p.text, p.dialog_back),
            );
            cells::paint(&painter, Pos2::ZERO, &buf, None);
        }
    }

    fn ready(&self) -> bool {
        true
    }
}

/// `win` on a 40×12 grid after two passes: the screen a terminal shows of it (`screen_of`), and
/// its rows as text.
fn shown<W: Window>(win: &mut W) -> (Screen, Vec<String>) {
    let mut drv = Driver::new(40.0 * CELL.x, 12.0 * CELL.y);
    drv.idle(win, 2);
    assert_eq!(cells::regions(&drv.ctx).len(), 1, "one region a pass");
    let screen = screen_of(&drv.ctx, &cells::layers(&drv.ctx), &[], 40, 12, None);
    let rows = (0..12).map(|y| cells::row_text(&screen.buf, y).0).collect();
    (screen, rows)
}

/// A picture's or a video's region in the terminal (until X7) is a hand-off box titled with its
/// kind, over the cells its screen filled under it — one box: the region's cells are not
/// "uncovered", so no second box is laid over them — and a click on it is the switch. A dialog
/// in cells over it covers it as it covers cells: its cells are the dialog's, and none of them
/// is the switch.
#[test]
fn x6_a_picture_or_a_videos_region_is_one_hand_off_box_covered_as_cells_are() {
    for (kind, title) in [
        (cells::Kind::Picture, "picture"),
        (cells::Kind::Video, "video"),
    ] {
        let (screen, rows) = shown(&mut Regioned { kind, over: None });
        let text = rows.join("\n");
        assert_eq!(
            screen.hand_offs,
            vec![],
            "{title}: no uncovered cells:\n{text}"
        );
        let inside = Cells::new(1, 1, 38, 10);
        assert_eq!(screen.regions, vec![inside], "{title}: the switch's cells");
        assert_eq!(
            text.matches(HAND_OFF).count(),
            1,
            "{title}: one box:\n{text}"
        );
        assert!(
            rows[1].starts_with("│┌") && rows[1].ends_with("┐│"),
            "{text}"
        );
        assert!(
            rows[1].contains(&format!(" {title} ")),
            "{title}: its title:\n{text}"
        );
        assert!(
            rows[2].starts_with("││ ") && !rows[2].contains('┌'),
            "not boxed twice:\n{text}"
        );
        assert!(rows[10].starts_with("│└"), "{title}: its foot:\n{text}");
    }
    // A dialog over the middle of it, where the box says `F12 shows it in the window`.
    let dialog = Cells::new(8, 4, 24, 4);
    let mut win = Regioned {
        kind: cells::Kind::Picture,
        over: Some(dialog),
    };
    let (screen, rows) = shown(&mut win);
    let text = rows.join("\n");
    assert!(rows[5].contains("a dialog"), "the dialog's cells:\n{text}");
    assert!(
        !text.contains(HAND_OFF),
        "the box's middle under it:\n{text}"
    );
    assert!(
        rows[1].contains(" picture "),
        "the rest of the box shows:\n{text}"
    );
    assert_eq!(screen.hand_offs, vec![], "{text}");
    let inside = Cells::new(1, 1, 38, 10);
    let clicks = |x: u16, y: u16| {
        screen
            .regions
            .iter()
            .any(|r| r.contains(Position::new(x, y)))
    };
    for y in 0..12 {
        for x in 0..40 {
            let at = Position::new(x, y);
            let want = inside.contains(at) && !dialog.contains(at);
            assert_eq!(clicks(x, y), want, "({x}, {y}): {:?}", screen.regions);
        }
    }
}
