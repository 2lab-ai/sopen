//! M40-bars through the terminal's backend (10 §6): scroll bars dragged by the bytes a terminal
//! sends for its mouse (`super::split`'s reports), the left list's — in the column beside the line
//! between the panels — and the text viewer's; and a drag whose release never comes.

use super::split::{dragged, report};
use super::*;
use crate::gui::term_input::tests::Decoder;

/// The rows of the ↑ and the ↓ of the scroll bar in column `x`.
fn bar(vt: &Vt, x: u16) -> (u16, u16) {
    let row = |glyph: &str| (1..vt.rows).find(|&y| vt.cell(x, y).symbol == glyph);
    let found = row("↑").zip(row("↓"));
    found.unwrap_or_else(|| panic!("no scroll bar in column {x}:\n{}", vt.text()))
}

/// What the screen shows once `sent` was played to a terminal of 100 × 30 on `fx`, after `first`.
fn screen(fx: &Fx, first: Vec<CEvent>, sent: &[u8]) -> Vt {
    let (mut b, tape, bytes) = backend(fx, 100, 30, true);
    let mut events = first;
    events.extend(Decoder::start().decode(sent));
    events.push(ctrl_q());
    assert_eq!(play(&mut b, &tape, fx, events), End::Closed);
    bytes.vt(100, 30)
}

/// The number of the file `moreNNN.txt` on row `y` of the left list.
fn file(vt: &Vt, y: u16) -> usize {
    let row = vt.part(y, 1, 20);
    let n = row
        .strip_prefix("more")
        .and_then(|r| r.get(..3)?.parse().ok());
    n.unwrap_or_else(|| panic!("no file on row {y}:\n{}", vt.text()))
}

/// The left list's thumb and arrows, by a terminal's reports: the rows follow and the line beside
/// the bar stays.
#[test]
fn m40_bars_a_lists_thumb_is_dragged_by_a_terminals_mouse_reports() {
    let still = screen(&fixture(200), vec![], b"");
    let (up, down) = bar(&still, 49);
    let sent = |bytes: Vec<u8>| screen(&fixture(200), vec![], &bytes);
    let end = sent(dragged((49, up + 1), &[(49, up + 5), (49, down - 1)]));
    // The head's row, then the rows: the last of them is the folder's last entry.
    assert!(end.part(down, 1, 20).contains("song"), "{}", end.text());
    let click = |y| dragged((49, y), &[]);
    let two = sent(
        [
            dragged((49, up + 1), &[(49, down - 1)]),
            click(up),
            click(up),
        ]
        .concat(),
    );
    assert_eq!(file(&two, up + 1), file(&end, up + 1) - 2, "two rows back");
    let corner = |vt: &Vt| vt.part(1, 48, 52);
    assert_eq!(corner(&end), corner(&still), "the line between the panels");
}

/// The text viewer's thumb: the text follows it, before it is let go.
#[test]
fn m40_bars_the_text_viewers_thumb_is_dragged_by_a_terminals_mouse_reports() {
    let long = || {
        let fx = fixture_with(0, &["z-long.txt"]);
        let lines: String = (1..=300).map(|k| format!("line {k}.\n")).collect();
        std::fs::write(format!("{}/z-long.txt", fx.root), lines).unwrap();
        fx
    };
    let open = || [typed("z"), vec![plain(KeyCode::Enter)]].concat();
    let first = |sent: &[u8]| {
        let vt = screen(&long(), open(), sent);
        let (up, down) = bar(&vt, 99);
        (up, down, vt)
    };
    let (up, down, vt) = first(b"");
    assert!(vt.row(up).contains("line 1."), "{}", vt.text());
    let held = report(0, (99, up + 1), 'M') + &report(32, (99, down - 1), 'M');
    let (.., vt) = first(held.as_bytes());
    assert!(vt.row(down).contains("line 300."), "held:\n{}", vt.text());
    let (.., vt) = first(&dragged((99, up + 1), &[(99, down - 1), (99, up + 1)]));
    assert!(vt.row(up).contains("line 1."), "back:\n{}", vt.text());
}

/// A release the terminal never sent (tmux, over another pane or its status line): the next report
/// that is no move of the held button lets the thumb go where the pointer last was, and what comes
/// after moves nothing. The control: a move of the held button there takes the thumb.
#[test]
fn m40_bars_a_release_that_never_comes_leaves_no_thumb_held() {
    let still = screen(&fixture(200), vec![], b"");
    let (up, down) = bar(&still, 49);
    let at = |code: Option<u8>| {
        // Reported on the title row, where nothing takes it; then a move of the button.
        let then = code.map_or(String::new(), |c| report(c, (60, 0), 'M'));
        let sent = report(0, (49, up + 1), 'M')
            + &report(32, (49, up + 9), 'M')
            + &then
            + &report(32, (60, down - 1), 'M');
        file(&screen(&fixture(200), vec![], sent.as_bytes()), up + 1)
    };
    let there = screen(
        &fixture(200),
        vec![],
        &dragged((49, up + 1), &[(49, up + 9)]),
    );
    let there = file(&there, up + 1);
    assert!(at(None) > there + 50, "the control: the button still held");
    for (code, what) in [
        (64, "the wheel up"),
        (65, "the wheel down"),
        (1, "the middle button"),
        (2, "the right button"),
        (0, "a press"),
        (35, "no button down"),
    ] {
        assert_eq!(at(Some(code)), there, "{what}");
    }
}

/// The same of a drag that is egui's own — the editor's selection: the wheel after it scrolls the
/// text and selects nothing more, and the click after that is a click, which selects nothing.
#[test]
fn m40_bars_a_release_that_never_comes_ends_a_selection() {
    // The words on screen in the selection's colours, a row each.
    let selected = |sent: &str| -> Vec<String> {
        let fx = fixture_with(0, &["z-long.txt"]);
        let lines: String = (1..=300).map(|k| format!("line {k}.\n")).collect();
        std::fs::write(format!("{}/z-long.txt", fx.root), lines).unwrap();
        let open = [typed("z"), vec![plain(KeyCode::F(4))]].concat();
        let vt = screen(&fx, open, sent.as_bytes());
        assert!(vt.text().contains("line 9."), "the editor:\n{}", vt.text());
        let ink = (Ink::Rgb(chrome::cga::BLUE), Ink::Rgb(chrome::cga::CYAN));
        let rows = (0..vt.rows).map(|y| {
            let cells = (0..vt.cols).map(|x| vt.cell(x, y));
            let marked = cells.filter(|c| (c.fg, c.bg) == ink);
            marked.map(|c| c.symbol.as_str()).collect::<String>()
        });
        rows.filter(|row| !row.is_empty()).collect()
    };
    let drag = [(0, 5), (32, 6), (32, 8)].map(|(code, y)| report(code, (60, y), 'M'));
    let drag = drag.concat();
    let two = selected(&drag);
    assert_eq!(two.len(), 2, "{two:?}");
    let wheel = drag + &report(65, (60, 17), 'M');
    assert_eq!(selected(&wheel), two, "the wheel ten rows further down");
    let click = wheel + &report(0, (60, 9), 'M') + &report(0, (60, 9), 'm');
    assert_eq!(selected(&click), [""; 0], "a click");
}
