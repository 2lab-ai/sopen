//! M40-split through the terminal's backend (10 §4): the line between the panels dragged by the
//! bytes a terminal sends for its mouse — SGR reports, read by crossterm's own parser on a pty
//! ([`Decoder`]) and played to the backend — alone, and beside a hand-off box, whose left border
//! column is the line's and whose every other cell is the switch's still.

use super::*;
use crate::gui::term_input::tests::Decoder;

/// The left button's report at cell (`x`, `y`), from 0: `code` 0 the button, 32 with the pointer
/// moving; `end` `M` down or moving, `m` up.
fn report(code: u8, (x, y): (u16, u16), end: char) -> String {
    format!("\x1b[<{code};{};{}{end}", x + 1, y + 1)
}

/// A drag's bytes from `from` through each of `to`, let go at the last.
fn dragged(from: (u16, u16), to: &[(u16, u16)]) -> Vec<u8> {
    let mut bytes = report(0, from, 'M');
    for at in to {
        bytes += &report(32, *at, 'M');
    }
    bytes += &report(0, *to.last().unwrap_or(&from), 'm');
    bytes.into_bytes()
}

/// The column the right frame starts at, on the frames' top row.
fn split(vt: &Vt) -> Vec<u16> {
    let is = |x: u16, corners: [&str; 2]| corners.contains(&vt.cell(x, 1).symbol.as_str());
    (1..vt.cols)
        .filter(|&x| is(x - 1, ["┐", "╗"]) && is(x, ["┌", "╔"]))
        .collect()
}

#[test]
fn m40_split_the_line_is_dragged_by_a_terminals_mouse_reports() {
    let fx = fixture(60);
    let (mut b, tape, bytes) = backend(&fx, 100, 30, true);
    let mut terminal = Decoder::start();
    let mut events = vec![plain(KeyCode::Down)];
    events.extend(terminal.decode(&dragged((50, 10), &[(55, 10), (62, 12)])));
    // Off the line a drag is no drag of it: on the rows, and on the left side's scroll bar.
    for from in [20, 61] {
        events.extend(terminal.decode(&dragged((from, 10), &[(from + 9, 10)])));
    }
    events.push(ctrl_q());
    assert_eq!(play(&mut b, &tape, &fx, events), End::Closed);
    let vt = bytes.vt(100, 30);
    assert_eq!(split(&vt), [62], "{}", vt.text());
    let left = vt.part(1, 0, 62);
    assert!(left.starts_with('╔') && left.ends_with('╗'), "{left}");
}

/// The song's preview is egui's, one hand-off box over the whole right side (`a_pane_the_window_
/// draws_in_egui_…`): a drag that starts on its left border column drags the line, and is no
/// click on the box; the column beside it is the box's still, and so is the border's old place.
#[test]
fn m40_split_the_line_beside_a_hand_off_box_is_dragged_and_the_box_still_switches() {
    let fx = fixture(0);
    let (mut b, tape, bytes) = backend(&fx, 100, 30, false);
    let mut terminal = Decoder::start();
    let mut events: Vec<CEvent> = (0..6).map(|_| plain(KeyCode::Down)).collect();
    events.extend(terminal.decode(&dragged((50, 10), &[(45, 10), (40, 10)])));
    for x in [41, 50, 99] {
        events.extend(terminal.decode(&dragged((x, 10), &[])));
    }
    events.push(ctrl_q());
    tape.0.borrow_mut().events.extend(events);
    // Where the box stands at each switch.
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let mut switch = |b: &mut Backend<Tape, Bytes>| -> io::Result<Option<String>> {
        seen.borrow_mut()
            .push(b.hand_offs.iter().map(|r| r.x).collect::<Vec<_>>());
        Ok(None)
    };
    let mut win = Shared(fx.b.clone());
    assert_eq!(b.run(&mut win, &mut switch).unwrap(), End::Closed);
    assert_eq!(
        *asked.borrow(),
        [[40], [40], [40]],
        "three clicks on the box, none on the line"
    );
    let vt = bytes.vt(100, 30);
    assert_eq!(split(&vt), [40], "{}", vt.text());
    assert!(
        (0..vt.rows).any(|y| vt.part(y, 40, 100).contains(HAND_OFF)),
        "the box, on its new side:\n{}",
        vt.text()
    );
}
