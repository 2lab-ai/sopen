//! F-wide-rest (10 §10): what sopen still laid out by the grid's cells in an ambiguous-wide
//! terminal, outside the dialog kit — a frame's title and the status row — each judged by the
//! real printer (`for_ambiguous_wide`): printed whole, or cut by sopen's own `…` (sent as `~`),
//! never cut by the printer; and in a terminal that draws such a glyph in one cell, laid out as
//! before.

use super::*;
use crate::gui::cells::Grid;
use crate::gui::Status;

/// A window that draws its whole grid in cells: a frame titled `title` (`cells::frame`) over all
/// of it but the status row, and that row saying `status` (`chrome::status_panel_cells`).
struct Framed {
    title: &'static str,
    status: Status,
}

impl Window for Framed {
    fn ui(&mut self, ui: &mut egui::Ui) {
        chrome::status_panel_cells(ui, "wide-rest-status", &self.status);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let grid = Grid::over(ui.max_rect());
                let mut buf = Buffer::empty(grid.all());
                cells::frame(&mut buf, grid.all(), self.title, true);
                cells::paint(ui.painter(), grid.origin, &buf, None);
            });
    }

    fn ready(&self) -> bool {
        true
    }
}

/// `win` on a `cols`×`rows` grid after two passes, in an ambiguous-wide terminal or not (`wide`):
/// the screen composed of its layers (`compose`) — every cell the window's — and, row by row, how
/// that terminal's printer lays it (`Term` with its `wide` on), a letter it lays in two cells
/// read once.
fn printed<W: Window>(win: &mut W, cols: u16, rows: u16, wide: bool) -> (Screen, Vec<String>) {
    let mut drv = Driver::new(f32::from(cols) * CELL.x, f32::from(rows) * CELL.y);
    cells::set_ambiguous_wide(&drv.ctx, wide);
    drv.idle(win, 2);
    let screen = compose(&drv.ctx, &cells::layers(&drv.ctx), cols, rows);
    assert_eq!(screen.hand_offs, vec![], "every cell is the window's");
    (screen.clone(), printed_rows(&screen))
}

/// `screen`'s rows as an ambiguous-wide terminal's printer lays them, a letter laid in two cells
/// read once.
fn printed_rows(screen: &Screen) -> Vec<String> {
    let mut t = Term::new(std::io::sink(), true);
    t.wide = true;
    t.draw(screen).expect("printed");
    let buf = t.shown().expect("printed");
    let a = buf.area;
    (a.top()..a.bottom())
        .map(|y| {
            (a.left()..a.right())
                .map(|x| buf[(x, y)].symbol())
                .collect()
        })
        .collect()
}

/// Row `y` of `screen` as the grid has it.
fn grid_row(screen: &Screen, y: u16) -> String {
    cells::row_text(&screen.buf, y).0
}

/// A folder's path, its last part Cyrillic: 22 cells on the grid, 38 in an ambiguous-wide terminal.
const TITLE: &str = "/srv/ветка-исправления";

/// F-wide-rest 1: a frame's title (`cells::frame`, every panel's, the viewers', the help's) in an
/// ambiguous-wide terminal is centred and cut by the cells that terminal lays it in, its blanks
/// in the frame's pen — one run, which the printer moves its letters into before the `═` that
/// ends it: the printer cuts nothing of it, and every letter shows. Not wide, it stands where it
/// always stood: centred by the grid's cells, a blank either side.
#[test]
fn wr_a_frames_title_prints_whole_in_an_ambiguous_wide_terminal() {
    let window = || Framed {
        title: TITLE,
        status: Status::default(),
    };
    let (screen, shown) = printed(&mut window(), 60, 12, true);
    assert!(prints_whole(&screen.buf, 0), "{:?}", shown[0]);
    assert!(shown[0].contains(&format!(" {TITLE} ")), "{:?}", shown[0]);
    assert!(!shown[0].contains('~'), "{:?}", shown[0]);
    // Centred as laid there: 38 cells in 60.
    let at = shown[0].find(TITLE).expect("the title");
    let before = shown[0][..at].chars().count();
    assert_eq!(before, (60 - 38) / 2, "{:?}", shown[0]);

    // A title longer than the frame is cut as ever, its end kept after `…` — by the cells that
    // terminal lays it in: the printer prints that `…` as `~`, and the end whole.
    let long = "/srv/ветка-исправления/документы/черновики/отчёты";
    let mut cut = Framed {
        title: long,
        status: Status::default(),
    };
    let (screen, shown) = printed(&mut cut, 40, 12, true);
    assert!(prints_whole(&screen.buf, 0), "{:?}", shown[0]);
    assert_eq!(
        shown[0].matches('~').count(),
        1,
        "the kit's cut: {:?}",
        shown[0]
    );
    let end = shown[0].split(" ~").nth(1).expect("the cut");
    let end = end.split(' ').next().unwrap_or_default();
    assert!(
        long.ends_with(end) && end.ends_with("отчёты"),
        "{:?}",
        shown[0]
    );

    // Not wide: as before — centred by the grid's cells (22 in 60), a blank either side.
    let (screen, _) = printed(&mut window(), 60, 12, false);
    let top = grid_row(&screen, 0);
    assert!(top.starts_with('╔') && top.ends_with('╗'), "{top:?}");
    let at = top.find(TITLE).expect("the title");
    assert_eq!(top[..at].chars().count(), (60 - 22) / 2, "{top:?}");
    assert!(top[..at].ends_with("═ "), "{top:?}");
}

/// F-wide-rest 1: a hand-off box's title (`hand_off`, 10 §11) is a frame's title too, laid out
/// after the pass by the screen's own terminal (`screen_of`): in an ambiguous-wide one it prints
/// whole.
#[test]
fn wr_a_hand_off_boxs_title_prints_whole_in_an_ambiguous_wide_terminal() {
    let ctx = egui::Context::default();
    cells::set_ambiguous_wide(&ctx, true);
    let titles = [(Pos2::new(8.0, 0.0), "Окно просмотра".to_string())];
    let screen = screen_of(&ctx, &[], &titles, 40, 10, None);
    let shown = printed_rows(&screen);
    assert!(prints_whole(&screen.buf, 0), "{:?}", shown[0]);
    assert!(shown[0].contains(" Окно просмотра "), "{:?}", shown[0]);
    cells::set_ambiguous_wide(&ctx, false);
    let screen = screen_of(&ctx, &[], &titles, 40, 10, None);
    let top = grid_row(&screen, 0);
    let at = top.find("Окно").expect("the title");
    assert_eq!(
        top[..at].chars().count(),
        (40 - 14) / 2,
        "as before: {top:?}"
    );
}

/// A refusal in Cyrillic, 49 cells on the grid, 91 laid in an ambiguous-wide terminal.
const REFUSED: &str = "не удалось открыть ветка-исправления: нет доступа";

/// F-wide-rest 3: the status row in an ambiguous-wide terminal. A refusal in the error colour is
/// a run of its own — the row's other cells are in the text's colour — and its blanks are now in
/// its colour too, so the printer moves its letters into them and cuts nothing; a hint, `·`
/// among its words, too long for the row as that terminal lays it is cut by sopen's `…` there,
/// never by the printer. Not wide, both are put as before: from the row's second cell, cut by the
/// grid's cells.
#[test]
fn wr_the_status_row_prints_whole_in_an_ambiguous_wide_terminal() {
    let hint = "Enter открывает · F3 просмотр · F4 правка · F5 копия · F6 перенос · F8 удаление";
    let cases = [(Status::error(REFUSED), true), (Status::info(hint), false)];
    for (status, whole) in cases {
        let text = status.text.clone();
        let mut win = Framed { title: "x", status };
        let (screen, shown) = printed(&mut win, 100, 8, true);
        let y = 7;
        assert!(prints_whole(&screen.buf, y), "{:?}", shown[usize::from(y)]);
        let row = &shown[usize::from(y)];
        if whole {
            assert!(row.contains(&text), "{row:?}");
        } else {
            assert_eq!(row.matches('~').count(), 1, "the kit's cut: {row:?}");
            let kept = row.trim().trim_end_matches('~');
            assert!(text.starts_with(kept) && kept.len() > 20, "{row:?}");
        }
        let (screen, _) = printed(&mut win, 100, 8, false);
        let want = cells::fit_start(&text, 98);
        assert_eq!(
            grid_row(&screen, y).trim_end(),
            format!(" {want}"),
            "as before"
        );
    }
}

/// F-wide-rest 3: the backend's own line on the status row (`say`: a dialog egui still draws, a
/// failure of the backend), laid out by the screen's terminal: in an ambiguous-wide one, whole.
#[test]
fn wr_the_backends_line_prints_whole_in_an_ambiguous_wide_terminal() {
    let ctx = egui::Context::default();
    cells::set_ambiguous_wide(&ctx, true);
    let screen = screen_of(&ctx, &[], &[], 100, 8, Some(REFUSED));
    let shown = printed_rows(&screen);
    assert!(prints_whole(&screen.buf, 6), "{:?}", shown[6]);
    assert!(shown[6].contains(REFUSED), "{:?}", shown[6]);
    cells::set_ambiguous_wide(&ctx, false);
    let screen = screen_of(&ctx, &[], &[], 100, 8, Some(REFUSED));
    assert_eq!(
        grid_row(&screen, 6).trim_end(),
        format!(" {REFUSED}"),
        "as before"
    );
}

/// A window of the title row alone (`chrome::title_row`) saying `place`, over a body of cells.
struct TitleRow(&'static str);

impl Window for TitleRow {
    fn ui(&mut self, ui: &mut egui::Ui) {
        chrome::title_panel(ui, "wide-rest-title", self.0);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let grid = Grid::over(ui.max_rect());
                let mut buf = Buffer::empty(grid.all());
                cells::fill(
                    &mut buf,
                    grid.all(),
                    Pen::new(chrome::PALETTE.text, chrome::PALETTE.back),
                );
                cells::paint(ui.painter(), grid.origin, &buf, None);
            });
    }

    fn ready(&self) -> bool {
        true
    }
}

/// A place longer than the title row holds: its end, a Cyrillic folder, is kept.
const PLACE: &str = "/srv/ветка-исправления/документы/черновики/отчёты за ноябрь";

/// F-wide-rest 7: the title row's place, in an ambiguous-wide terminal, is cut by the cells that
/// terminal lays it in — its end kept after sopen's `…` (printed `~`) — and put with the blanks
/// its letters take: the printer cuts nothing of it, and its last folder shows whole. Not wide,
/// it is cut by the grid's cells, from the cell after the tool's block, as before.
#[test]
fn wr_the_title_rows_place_prints_whole_in_an_ambiguous_wide_terminal() {
    chrome::set_test_now(Some(0));
    let (screen, shown) = printed(&mut TitleRow(PLACE), 70, 6, true);
    assert!(prints_whole(&screen.buf, 0), "{:?}", shown[0]);
    assert_eq!(
        shown[0].matches('~').count(),
        1,
        "the kit's `…`: {:?}",
        shown[0]
    );
    let end = shown[0].split('~').nth(1).unwrap_or_default();
    let end = end
        .split(" │")
        .next()
        .unwrap_or_default()
        .split(" |")
        .next()
        .unwrap_or_default();
    let end = end.trim_end();
    assert!(
        PLACE.ends_with(end) && end.ends_with("отчёты за ноябрь"),
        "{:?}",
        shown[0]
    );

    let (screen, _) = printed(&mut TitleRow(PLACE), 70, 6, false);
    let top = grid_row(&screen, 0);
    let block = format!(" {} ", chrome::PROGRAM);
    assert!(top.starts_with(&format!("{block} …")), "as before: {top:?}");
    assert!(top.contains("отчёты за ноябрь"), "{top:?}");
    chrome::set_test_now(None);
}

/// One glyph of each run of box lines and blocks one cell wide everywhere (none of them of
/// ambiguous width), which the printer still takes for a frame's where it is no name's.
const ONE_CELL: [&str; 4] = ["╌", "╴", "░", "▖"];

/// F-wide-rest 8: a box line or block one cell wide everywhere — `╌ ╍ ╎ ╏`, the half lines
/// `╴ … ╿`, `▐ ░` and the quadrants — has a stand-in too where the printer takes it for a frame's
/// (`stand_ins`, as `chrome` judges): put so (`cells::put_in`), it ends no run, and the letters
/// before it reach the blanks after it. Between two letters (`a╌b`) it is a name's and stays.
#[test]
fn wr_a_one_cell_box_line_ends_no_run() {
    let p = chrome::PALETTE;
    let text = Pen::new(p.text, p.back);
    for g in ONE_CELL {
        let line = format!("ветка{g}{g}x and more");
        let area = Cells::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        cells::fill(&mut buf, area, text);
        cells::put_in(&mut buf, 0, 0, &line, 40, text, true);
        let screen = Screen {
            buf,
            caret: None,
            hand_offs: vec![],
            regions: vec![],
            pictures: vec![],
        };
        let shown = printed_rows(&screen);
        assert!(prints_whole(&screen.buf, 0), "{g}: {:?}", shown[0]);
        assert!(shown[0].starts_with("ветка"), "{g}: {:?}", shown[0]);
        assert!(
            !shown[0].contains(g),
            "{g} has its stand-in: {:?}",
            shown[0]
        );
        assert_eq!(stand_ins(&format!("a{g}b")), format!("a{g}b"), "a name's");
    }
    // Every one of them has one where a letter before it needs room, and it is no frame's glyph;
    // `░` is `.`, so a bar after a word (`ёёё ███░░░`) keeps its two parts.
    assert_eq!(stand_ins("ёёё ███░░░"), "ёёё ###...");
    let ranges = [
        (0x254C, 0x254F),
        (0x2574, 0x257F),
        (0x2590, 0x2591),
        (0x2596, 0x259F),
    ];
    for (from, to) in ranges {
        for c in (from..=to).filter_map(char::from_u32) {
            let line = format!("ё {c} ");
            let shown = stand_ins(&line);
            let s = shown.trim_start_matches('ё').trim();
            assert!(s.is_ascii() && s.chars().count() == 1, "{c}: {s:?}");
        }
    }
}

/// F-wide-rest: a letter of ambiguous width that its screen lays in two cells itself — its second
/// cell's symbol empty, as a printed wide glyph's second cell is — is one glyph of both cells to
/// the printer: it needs no blank after it and nothing moves, so `ёё` then `ab` right against a
/// frame's line prints whole; a letter with no such cell after it still needs its blank. Composed
/// (`lay`), the empty cell stays empty; the `SOPEN_CELLS` text reads the letter once.
#[test]
fn wr_a_letter_its_screen_lays_in_two_cells_moves_nothing() {
    let p = chrome::PALETTE;
    let text = Pen::new(p.text, p.back);
    let line = Pen::new(p.frame_idle.color, p.back);
    let row = |paired: bool| {
        let area = Cells::new(0, 0, 8, 1);
        let mut buf = Buffer::empty(area);
        cells::fill(&mut buf, area, text);
        for x in [0, 2] {
            cells::put(&mut buf, x, 0, "ё", 1, text);
            if paired {
                buf[(x + 1, 0)].set_symbol("");
            }
        }
        cells::put(&mut buf, 4, 0, "ab", 2, text);
        cells::put(&mut buf, 6, 0, "│", 1, line);
        Screen {
            buf,
            caret: Some(Position::new(4, 0)),
            hand_offs: vec![],
            regions: vec![],
            pictures: vec![],
        }
    };
    let screen = row(true);
    assert!(prints_whole(&screen.buf, 0));
    let mut t = Term::new(std::io::sink(), true);
    t.wide = true;
    t.draw(&screen).unwrap();
    let shown = t.shown().unwrap();
    let cells: Vec<&str> = (0..8).map(|x| shown[(x, 0)].symbol()).collect();
    assert_eq!(cells, ["ё", "", "ё", "", "a", "b", "|", " "]);
    assert_eq!(
        t.cursor(),
        Some(Position::new(4, 0)),
        "the caret where `a` is"
    );
    // A click on its second cell lands on that cell, the letter's right half, as a wide glyph's.
    assert_eq!((t.grid_column(0, 0), t.grid_column(1, 0)), (0, 1));
    // The control: the same row without the marks, the letters' blanks missing — cut.
    assert!(!prints_whole(&row(false).buf, 0));
    // Composed, the mark stays; the `SOPEN_CELLS` receipt reads every cell — the mark a blank —
    // and its reader takes the row whole.
    let mut composed = Buffer::empty(Cells::new(0, 0, 8, 1));
    for x in 0..8u16 {
        let cell = screen.buf[(x, 0)].clone();
        assert!(lay(&mut composed, x, 0, &cell, 1));
    }
    assert_eq!(composed[(1, 0)].symbol(), "");
    let receipt = cells_text(
        &Screen {
            buf: composed,
            caret: screen.caret,
            hand_offs: vec![],
            regions: vec![],
            pictures: vec![],
        },
        None,
    );
    let read = read_cells(&receipt);
    assert_eq!((read.cols, read.rows, read.caret), (8, 1, Some((4, 0))));
    let glyphs: Vec<&str> = read.cells.iter().map(|(g, _, _)| g.as_str()).collect();
    assert_eq!(glyphs, ["ё", " ", "ё", " ", "a", "b", "│", " "]);
}

/// The field's pen and the frame's, as cells read them back.
fn pens() -> (Pen, Pen) {
    let p = chrome::PALETTE;
    (
        Pen::new(p.field_text, chrome::cga::BLACK),
        Pen::new(p.frame_idle.color, p.back),
    )
}

/// `screen` printed in an ambiguous-wide terminal: the printer's own screen, the cells its first
/// print sends ([`every_cell`] of it), and the VT the bytes leave, with its cursor.
fn printed_vt(screen: &Screen) -> (Buffer, Vec<(u16, u16)>, Vt) {
    let bytes = Bytes::default();
    let mut t = Term::new(bytes.clone(), true);
    t.wide = true;
    t.draw(screen).unwrap();
    let shown = t.shown().unwrap().clone();
    let a = screen.buf.area;
    let mut vt = Vt::wide(a.width, a.height);
    vt.alt = true;
    vt.feed(&bytes.0.borrow());
    (shown.clone(), every_cell(&shown), vt)
}

/// F-wide-rest: a later write over a field's laid letter but not its mark — a frame's line laid
/// over its first cell (`lay`, as a hand-off frame or a later layer's edge does) — leaves a mark
/// with no letter. The printer reads it as a blank in its own pen: printed, at its own column, the
/// next cell where the grid has it.
#[test]
fn wr_a_mark_a_later_write_leaves_alone_prints_as_a_blank() {
    let (field, line) = pens();
    let mut laid = Buffer::empty(Cells::new(0, 0, 4, 1));
    let area = laid.area;
    cells::fill(&mut laid, area, field);
    cells::put_laid(&mut laid, 0, 0, "ё", 2, field);
    cells::put(&mut laid, 2, 0, "ab", 2, field);
    let mut screen = Buffer::empty(Cells::new(0, 0, 4, 1));
    for x in 0..4u16 {
        assert!(lay(&mut screen, x, 0, &laid[(x, 0)], 1));
    }
    let mut over = Buffer::empty(Cells::new(0, 0, 1, 1));
    cells::put(&mut over, 0, 0, "│", 1, line);
    assert!(lay(&mut screen, 0, 0, &over[(0, 0)], 1));
    assert_eq!(screen[(1, 0)].symbol(), "", "the mark left");
    let screen = Screen {
        buf: screen,
        caret: Some(Position::new(2, 0)),
        hand_offs: vec![],
        regions: vec![],
        pictures: vec![],
    };
    let (shown, sent, vt) = printed_vt(&screen);
    assert_eq!(shown[(1, 0)].symbol(), " ");
    assert_eq!(shown[(1, 0)].bg, laid[(1, 0)].bg, "in its own pen");
    assert!(sent.contains(&(1, 0)), "{sent:?}");
    let row: Vec<&str> = (0..4).map(|x| vt.cell(x, 0).symbol.as_str()).collect();
    assert_eq!(row, ["|", " ", "a", "b"]);
    assert_eq!((vt.x, vt.y), (2, 0), "the caret at `a`");
}

/// F-wide-rest: a field's laid letter whose layer's clip ends between its cells — the letter
/// outside, its mark inside (a dialog cut by the grid) — leaves the mark alone on the screen:
/// composed (`lay_layer`) and printed, a blank in its pen; the cells after it where the grid has
/// them.
#[test]
fn wr_a_mark_its_layers_clip_leaves_alone_prints_as_a_blank() {
    let (field, _) = pens();
    let mut buf = Buffer::empty(Cells::new(0, 0, 4, 1));
    let area = buf.area;
    cells::fill(&mut buf, area, field);
    cells::put_laid(&mut buf, 1, 0, "ё", 2, field);
    cells::put(&mut buf, 3, 0, "a", 1, field);
    let l = Layer {
        origin: Pos2::ZERO,
        layer: egui::LayerId::background(),
        // From cell 2: the letter's cell is outside, its mark inside.
        clip: Rect::from_min_max(Pos2::new(16.0, 0.0), Pos2::new(32.0, 16.0)),
        buf: buf.clone(),
        caret: None,
    };
    let mut screen = Buffer::empty(Cells::new(0, 0, 4, 1));
    let area = screen.area;
    let body = Pen::new(chrome::PALETTE.text, chrome::PALETTE.back);
    cells::fill(&mut screen, area, body);
    let mut covered = vec![false; 4];
    lay_layer(&mut screen, &mut covered, &l, 4, 1);
    assert_eq!(covered, [false, false, true, true]);
    assert_eq!(screen[(2, 0)].symbol(), "");
    let screen = Screen {
        buf: screen,
        caret: None,
        hand_offs: vec![],
        regions: vec![],
        pictures: vec![],
    };
    let (shown, sent, vt) = printed_vt(&screen);
    assert_eq!(
        (shown[(2, 0)].symbol(), shown[(2, 0)].bg),
        (" ", buf[(2, 0)].bg)
    );
    assert!(sent.contains(&(2, 0)), "{sent:?}");
    assert_eq!(vt.cell(3, 0).symbol, "a");
}

/// F-wide-rest: a laid letter after a resize — the terminal's screen unknown, printed whole —
/// stands at its cells: `ё` over 0 and 1, `a` at 2, the caret before `a`; and a letter laid at the
/// row's last cell, its mark past the screen, is cut at the edge as ever, nothing printed past it.
#[test]
fn wr_a_laid_letter_prints_at_its_cells_after_a_resize_and_at_the_edge() {
    let (field, _) = pens();
    let screen = |cols: u16| {
        let mut buf = Buffer::empty(Cells::new(0, 0, cols, 1));
        let area = buf.area;
        cells::fill(&mut buf, area, field);
        cells::put_laid(&mut buf, 0, 0, "ё", 2, field);
        cells::put(&mut buf, 2, 0, "a", 1, field);
        Screen {
            buf,
            caret: Some(Position::new(2, 0)),
            hand_offs: vec![],
            regions: vec![],
            pictures: vec![],
        }
    };
    let bytes = Bytes::default();
    let mut t = Term::new(bytes.clone(), true);
    t.wide = true;
    t.draw(&screen(6)).unwrap();
    t.forget();
    bytes.0.borrow_mut().clear();
    t.draw(&screen(8)).unwrap();
    let mut vt = Vt::wide(8, 1);
    vt.alt = true;
    vt.feed(&bytes.0.borrow());
    let row: Vec<&str> = (0..3).map(|x| vt.cell(x, 0).symbol.as_str()).collect();
    assert_eq!(row, ["ё", "", "a"]);
    assert_eq!((vt.x, vt.y), (2, 0));
    // At the edge: `ab` and `ё` in the last of 4 cells, its mark past the row.
    let mut buf = Buffer::empty(Cells::new(0, 0, 4, 1));
    let area = buf.area;
    cells::fill(&mut buf, area, field);
    cells::put(&mut buf, 0, 0, "ab", 2, field);
    cells::put_laid(&mut buf, 3, 0, "ё", 2, field);
    let edge = Screen {
        buf,
        caret: Some(Position::new(3, 0)),
        hand_offs: vec![],
        regions: vec![],
        pictures: vec![],
    };
    let (shown, _, vt) = printed_vt(&edge);
    let row: Vec<&str> = (0..4).map(|x| shown[(x, 0)].symbol()).collect();
    assert_eq!(
        row,
        ["a", "b", " ", "~"],
        "cut a cell early, never past the edge"
    );
    assert_eq!((vt.x, vt.y), (3, 0));
}

/// F-wide-rest 4: a box line or block a cell wide everywhere keeps its glyph where no letter
/// before it in its run needs a blank — the printer sends it as it is there, and cuts nothing:
/// `git branch -D ░x`, a progress bar `███▓░░░` (its blocks `#` as the printer sends them, `░`
/// as written); after a Cyrillic word in the same run it has its stand-in, `ветка .x`.
#[test]
fn wr_a_one_cell_line_has_its_stand_in_only_where_a_letter_needs_room() {
    assert_eq!(stand_ins("git branch -D ░x"), "git branch -D ░x");
    assert_eq!(stand_ins("a ╌ b"), "a ╌ b");
    assert_eq!(stand_ins("███▓░░░  42%"), "####░░░  42%");
    assert_eq!(stand_ins("ветка ░x"), "ветка .x");
    assert_eq!(
        stand_ins("ветка ─ x ░y"),
        "ветка - x .y",
        "a stand-in ends no run"
    );
    assert_eq!(
        stand_ins("ab ░ ветка ░x"),
        "ab ░ ветка .x",
        "a line kept ends one"
    );
}

/// F-wide-rest 8: one rule for a box line that is a name's — between two glyphs that are no blank
/// and no frame's, a glyph of no width (U+200B) counting as none, as the buffer drops it: where
/// the printer takes a box line in a text put into cells for a frame's (`chrome`), `stand_ins`
/// gives it its stand-in, and nowhere else.
#[test]
fn wr_stand_ins_and_the_printer_take_the_same_lines_for_frames() {
    let p = chrome::PALETTE;
    let pen = Pen::new(p.text, p.back);
    for text in [
        "a─b",
        "a ─b",
        " \u{200B}─b",
        "a\u{200B}─b",
        "ё─ё",
        "a──b",
        "─a",
        "a─",
    ] {
        let area = Cells::new(0, 0, 12, 1);
        let mut buf = Buffer::empty(area);
        cells::fill(&mut buf, area, pen);
        cells::put(&mut buf, 1, 0, text, 10, pen);
        let shown = stand_ins(text);
        let kept: Vec<bool> = (shown.chars().filter(|c| cells::width(&c.to_string()) > 0))
            .filter(|c| *c == '─' || *c == '-')
            .map(|c| c == '─')
            .collect();
        let content: Vec<bool> = (1..11u16)
            .filter(|&x| buf[(x, 0)].symbol() == "─")
            .map(|x| !chrome(&buf, x, 0))
            .collect();
        assert_eq!(kept, content, "{text:?}: {shown:?}");
    }
}
