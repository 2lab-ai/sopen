//! X7-draw2 (10 §8, §14): pictures in every terminal, through the backend's bytes in the strict
//! [`Vt`] — the start's answers on a pty and the pick reaching the backend (TP-1's rows); iTerm2's
//! and sixel's composition (a picture written into its cells, reprinted over when a cell layer or
//! an egui dialog covers it, when it moves or goes, the screen erased on leaving: no cell left
//! holding one); half blocks as cells (exact glyphs and colours, through the 256-colour table,
//! one pixel a cell in an ambiguous-wide terminal, a dialog over them winning); and the browser's
//! preview and view in each.

use super::kitty::{picture_fixture, Pictured};
use super::*;
use crate::config::Pictures;

/// A backend on a scripted 60 × 20 terminal whose cell is 8 × 16 pixels, `pictures` the owner's
/// `SOPEN_PICTURES`.
pub(in crate::gui::term) fn backend_for(
    pictures: Pictures,
    truecolor: bool,
) -> (Backend<Tape, Bytes>, Tape, Bytes) {
    let tape = Tape::default();
    {
        let mut s = tape.0.borrow_mut();
        s.size = (60, 20);
        s.cell = Some((8, 16));
    }
    let bytes = Bytes::default();
    let mut b = Backend::new(tape.clone(), bytes.clone(), skin(), truecolor);
    b.pictures_set = pictures::setting(Some(pictures.word()), None).unwrap();
    (b, tape, bytes)
}

/// One pass of `win` and its screen printed: the bytes it wrote.
fn frame(b: &mut Backend<Tape, Bytes>, bytes: &Bytes, win: &mut Pictured) -> String {
    let from = bytes.0.borrow().len();
    b.pass(win, vec![]).unwrap();
    b.draw().unwrap();
    bytes.text()[from..].to_string()
}

/// The terminal's screen after the whole stream in `bytes`, its cells 8 × 16 pixels.
pub(in crate::gui::term) fn screen(bytes: &Bytes, cols: u16, rows: u16) -> Vt {
    let mut vt = Vt::new(cols, rows);
    vt.cell_px = (8, 16);
    vt.feed(&bytes.0.borrow());
    vt
}

/// The cells of `r`, row by row.
fn cells_of(r: Cells) -> Vec<(u16, u16)> {
    (r.top()..r.bottom())
        .flat_map(|y| (r.left()..r.right()).map(move |x| (x, y)))
        .collect()
}

/// iTerm2's and sixel's composition (10 §8): a picture region → one image written at its
/// top-left cell, every cell of the region holding it (sixel: its pixels, cut to whole bands,
/// stay inside them); the same screen again → no bytes; a dialog of cells over part of it → the
/// region's cells all printed again, none holding it, the dialog and the stand-in shown; the
/// dialog gone → written again; moved → the old cells reprinted, the new ones holding it; gone →
/// none holding it; the terminal left → the screen erased before it is, nothing held.
#[test]
fn x7_an_inline_picture_is_written_into_its_cells_and_printed_over_when_it_goes() {
    for pictures in [Pictures::Iterm2, Pictures::Sixel] {
        let at = Cells::new(5, 3, 20, 8);
        let (mut b, _tape, bytes) = backend_for(pictures, true);
        let mut win = Pictured::new(at);
        b.enter().unwrap();
        frame(&mut b, &bytes, &mut win);
        let vt = screen(&bytes, 60, 20);
        assert_eq!(vt.images.len(), 1, "{pictures:?}: one image");
        assert_eq!(vt.images[0].sixel, pictures == Pictures::Sixel);
        assert_eq!(vt.held(), cells_of(at), "{pictures:?}: its cells hold it");
        assert!(vt.graphics.is_empty(), "no kitty command");
        assert_eq!(frame(&mut b, &bytes, &mut win), "", "no change, no bytes");
        // A dialog of cells over part of it.
        win.over = Some(Cells::new(20, 8, 20, 6));
        frame(&mut b, &bytes, &mut win);
        let vt = screen(&bytes, 60, 20);
        assert_eq!(vt.held(), [], "{pictures:?}: printed over");
        let text = vt.text();
        assert!(text.contains("a dialog"), "{text}");
        assert!(text.contains(" picture "), "the stand-in shows: {text}");
        // The dialog gone: written again.
        win.over = None;
        frame(&mut b, &bytes, &mut win);
        let vt = screen(&bytes, 60, 20);
        assert_eq!((vt.images.len(), vt.held()), (2, cells_of(at)));
        // Moved two rows down.
        win.at = Cells::new(5, 5, 20, 8);
        frame(&mut b, &bytes, &mut win);
        let vt = screen(&bytes, 60, 20);
        assert_eq!(vt.held(), cells_of(win.at), "{pictures:?}: moved");
        // Gone.
        win.gone = true;
        frame(&mut b, &bytes, &mut win);
        assert_eq!(screen(&bytes, 60, 20).held(), [], "{pictures:?}: gone");
        // Back, then the terminal left.
        win.gone = false;
        frame(&mut b, &bytes, &mut win);
        let from = bytes.0.borrow().len();
        b.leave();
        let left = bytes.text()[from..].to_string();
        let erased = left.find("\x1b[2J").expect("erased");
        assert!(erased < left.find(LEAVE).unwrap(), "{left:?}");
        let mut vt = Vt::new(60, 20);
        let all = bytes.text();
        vt.feed(&all.as_bytes()[..all.rfind(LEAVE).unwrap()]);
        assert_eq!(
            vt.held(),
            [],
            "{pictures:?}: nothing left before the main screen"
        );
    }
}

/// Review round 1: the cells under an iTerm2 or a sixel picture are printed blank in the
/// picture's black before it is written (`blank_under`) — never the region's stand-in, whose
/// frame and words would show where the picture leaves a margin or a band short; the receipt's
/// grid (the screen's own cells) still has the stand-in.
#[test]
fn x7_the_cells_under_an_inline_picture_are_printed_black_first() {
    let back = Ink::Rgb(chrome::PALETTE.picture_back);
    for pictures in [Pictures::Iterm2, Pictures::Sixel] {
        let at = Cells::new(5, 3, 20, 8);
        let (mut b, _tape, bytes) = backend_for(pictures, true);
        let mut win = Pictured::new(at);
        b.enter().unwrap();
        frame(&mut b, &bytes, &mut win);
        let vt = screen(&bytes, 60, 20);
        assert_eq!(vt.held(), cells_of(at), "{pictures:?}: written");
        for (x, y) in cells_of(at) {
            let cell = vt.cell(x, y);
            assert_eq!(
                (cell.symbol.as_str(), cell.bg),
                (" ", back),
                "{pictures:?}: ({x}, {y}) printed black under it"
            );
        }
        let grid = cells_text(&b.screen(), None);
        assert!(
            grid.contains(" picture "),
            "the receipt has the stand-in:\n{grid}"
        );
    }
}

/// An egui dialog (not cells) over an iTerm2 or a sixel picture: its box covers the picture,
/// whose cells are printed again — never written over the box.
#[test]
fn x7_an_egui_dialog_over_an_inline_picture_prints_its_cells_again() {
    for pictures in [Pictures::Iterm2, Pictures::Sixel] {
        let (mut b, _tape, bytes) = backend_for(pictures, true);
        let mut win = Pictured::new(Cells::new(2, 2, 56, 15));
        b.enter().unwrap();
        frame(&mut b, &bytes, &mut win);
        assert!(!screen(&bytes, 60, 20).held().is_empty());
        win.modal = true;
        frame(&mut b, &bytes, &mut win);
        frame(&mut b, &bytes, &mut win);
        let vt = screen(&bytes, 60, 20);
        assert_eq!(vt.held(), [], "{pictures:?}");
        assert_eq!(vt.images.len(), 1, "not written again under the box");
        assert!(vt
            .text()
            .contains("a dialog the terminal does not draw yet"));
    }
}

/// A 4 × 4 picture of sixteen colours.
pub(in crate::gui::term) fn four_by_four() -> cells::Picture {
    let pixels = image::RgbaImage::from_fn(4, 4, |x, y| {
        image::Rgba([
            (x * 60 + 10) as u8,
            (y * 60 + 20) as u8,
            (x * y * 15) as u8,
            255,
        ])
    });
    cells::Picture {
        key: 0x44,
        pixels: Arc::new(pixels),
    }
}

/// Half blocks (10 §8): a 4 × 4 picture in a region of 4 × 2 cells of 8 × 16 pixels is these
/// cells on the terminal — `▀`, its foreground the upper pixel, its background the lower, sent
/// as RGB (truecolor) or through the 256-colour table — no escape protocol written, and
/// `SOPEN_CELLS`' grid has them; a dialog of cells over part of them wins there.
#[test]
fn x7_half_blocks_are_the_screens_cells() {
    for truecolor in [true, false] {
        let at = Cells::new(5, 3, 4, 2);
        let (mut b, _tape, bytes) = backend_for(Pictures::Blocks, truecolor);
        let mut win = Pictured::new(at);
        win.picture = four_by_four();
        b.enter().unwrap();
        frame(&mut b, &bytes, &mut win);
        let vt = screen(&bytes, 60, 20);
        assert!(vt.graphics.is_empty() && vt.images.is_empty(), "cells only");
        let ink = |c: egui::Color32| match truecolor {
            true => Ink::Rgb(c),
            false => Ink::Index(cells::index256(c)),
        };
        let px = &win.picture.pixels;
        let colour = |x: u32, y: u32| {
            let p = px.get_pixel(x, y).0;
            egui::Color32::from_rgb(p[0], p[1], p[2])
        };
        for y in 0..2u16 {
            for x in 0..4u16 {
                let cell = vt.cell(at.x + x, at.y + y);
                let (top, bottom) = (
                    colour(u32::from(x), 2 * u32::from(y)),
                    colour(u32::from(x), 2 * u32::from(y) + 1),
                );
                assert_eq!(
                    (cell.symbol.as_str(), cell.fg, cell.bg),
                    ("▀", ink(top), ink(bottom)),
                    "truecolor {truecolor}: cell ({x}, {y})"
                );
            }
        }
        let grid = cells_text(&b.screen(), None);
        assert!(
            grid.contains("▀▀▀▀"),
            "the receipt's grid has them:\n{grid}"
        );
    }
    // A dialog over the right half and below: its cells, the left half still blocks.
    let at = Cells::new(5, 3, 4, 2);
    let (mut b, _tape, bytes) = backend_for(Pictures::Blocks, true);
    let mut win = Pictured::new(at);
    win.picture = four_by_four();
    win.over = Some(Cells::new(7, 3, 12, 5));
    b.enter().unwrap();
    frame(&mut b, &bytes, &mut win);
    let vt = screen(&bytes, 60, 20);
    let dialog_back = Ink::Rgb(chrome::PALETTE.dialog_back);
    for y in 3..5 {
        assert_eq!(vt.cell(5, y).symbol, "▀", "row {y}: the left half shows");
        assert_eq!(vt.cell(6, y).symbol, "▀");
        for x in 7..9 {
            let cell = vt.cell(x, y);
            assert!(
                cell.symbol != "▀" && cell.bg == dialog_back,
                "({x}, {y}): the dialog's"
            );
        }
    }
}

/// In an ambiguous-wide terminal `▀` takes two cells (East Asian Width A): a half-block cell is
/// a blank in the mean of its two pixels there, one cell, no row broken.
#[test]
fn x7_half_blocks_in_an_ambiguous_wide_terminal_are_blanks_of_the_mean() {
    let at = Cells::new(5, 3, 4, 2);
    let (mut b, tape, bytes) = backend_for(Pictures::Blocks, true);
    tape.0.borrow_mut().ambiguous = true;
    let mut win = Pictured::new(at);
    win.picture = four_by_four();
    b.enter().unwrap();
    frame(&mut b, &bytes, &mut win);
    let mut vt = Vt::wide(60, 20);
    vt.feed(&bytes.0.borrow());
    let px = &win.picture.pixels;
    for y in 0..2u16 {
        for x in 0..4u16 {
            let (gx, gy) = (u32::from(x), 2 * u32::from(y));
            let mean = |c: usize| {
                let a = u16::from(px.get_pixel(gx, gy).0[c]);
                let b = u16::from(px.get_pixel(gx, gy + 1).0[c]);
                (a + b).div_ceil(2) as u8
            };
            let cell = vt.cell(at.x + x, at.y + y);
            assert_eq!(
                (cell.symbol.as_str(), cell.bg),
                (
                    " ",
                    Ink::Rgb(egui::Color32::from_rgb(mean(0), mean(1), mean(2)))
                ),
                "cell ({x}, {y})"
            );
        }
    }
    assert!(!bytes.text().contains('▀'), "no ▀ sent to it");
}

/// TP-1 on a pty (10 §8): WezTerm 20240203's reply to the whole round trip (measured,
/// 2026-12-01) is read as such — kitty's `OK`, DA1's `4`, XTVERSION's WezTerm,
/// `ReportCellSize`'s 2× cell, `CSI 16 t`'s — and the probe ends at the attributes; written in
/// four pieces cut inside XTVERSION's name, inside a number and between `ESC` and `\` (review
/// round 1: a reply split across reads), it reads the same.
#[test]
fn x7_the_probe_reads_wezterms_whole_reply_on_a_pty() {
    let reply = "\x1b[1;2R\x1b_Gi=31;OK\x1b\\\x1b[6;37;17t\x1bP>|WezTerm 20240203-110809-5046fc22\
                 \x1b\\\x1b]1337;ReportCellSize=18.5;8.5;2.0\x1b\\\x1b[?65;4;6;18;22c";
    let (master, slave) = pty();
    // SAFETY: the slave this test opened; a zeroed termios is overwritten by tcgetattr.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(slave, &mut t), 0);
        libc::cfmakeraw(&mut t);
        assert_eq!(libc::tcsetattr(slave, libc::TCSANOW, &t), 0);
    }
    let terminal = std::thread::spawn(move || {
        let mut got = Vec::new();
        let until = Instant::now() + Duration::from_secs(5);
        while !got.ends_with(b"\x1b[c") && Instant::now() < until {
            let left = until.saturating_duration_since(Instant::now());
            if wait_input(master, left).unwrap() == Input::Ready {
                let mut chunk = [0u8; 256];
                // SAFETY: reads into a live buffer from the master this test opened.
                let n = unsafe { libc::read(master, chunk.as_mut_ptr().cast(), chunk.len()) };
                assert!(n > 0, "the master read");
                got.extend_from_slice(&chunk[..n as usize]);
            }
        }
        let cuts = [
            reply.find("0203").unwrap(),
            reply.find("18.").unwrap() + 3,
            reply.rfind("2.0\x1b").unwrap() + 4,
        ];
        let mut from = 0;
        for to in cuts.into_iter().chain([reply.len()]) {
            let piece = &reply.as_bytes()[from..to];
            // SAFETY: writes a live buffer to the master this test opened.
            unsafe { libc::write(master, piece.as_ptr().cast(), piece.len()) };
            std::thread::sleep(Duration::from_millis(20));
            from = to;
        }
        String::from_utf8(got).unwrap()
    });
    let probed = probed(slave, HANG * 2);
    let asked = joined(terminal);
    // SAFETY: closes the two ends this test opened.
    unsafe {
        libc::close(slave);
        libc::close(master);
    }
    assert!(
        asked.ends_with("\x1b[16t\x1b[>q\x1b]1337;ReportCellSize\x1b\\\x1b[c"),
        "{asked:?}"
    );
    let p = probed.pictures;
    assert!(p.kitty && p.sixel && p.cell_report, "{p:?}");
    assert_eq!(p.version, Some(pictures::Version::WezTerm));
    assert_eq!((p.cell, p.reported), (Some((17, 37)), Some((17, 37))));
}

/// The pick reaches the backend (10 §8): DA1's `4` with the cell's size → sixel, written as one;
/// `ReportCellSize` → iTerm2's; nothing → half blocks, cells; `TERM_PROGRAM=iTerm.app` in the
/// backend's environment → iTerm2's, but not with `HC_TERMINAL_ID` — each with its help line.
#[test]
fn x7_the_pick_reaches_the_backend() {
    let at = Cells::new(5, 3, 20, 8);
    let run = |answers: pictures::Answers, env: pictures::Env| {
        let tape = Tape::default();
        {
            let mut s = tape.0.borrow_mut();
            s.size = (60, 20);
            s.cell = Some((8, 16));
            s.answers = answers;
        }
        let bytes = Bytes::default();
        let mut b = Backend::new(tape.clone(), bytes.clone(), skin(), true);
        b.env = env;
        b.enter().unwrap();
        frame(&mut b, &bytes, &mut Pictured::new(at));
        let line = b.pick.unwrap().line();
        (line, screen(&bytes, 60, 20))
    };
    let none = pictures::Env::default();
    let (line, vt) = run(
        pictures::Answers {
            sixel: true,
            ..Default::default()
        },
        none.clone(),
    );
    assert_eq!(line, "pictures: sixel (DA1 says 4)");
    assert!(vt.images[0].sixel);
    let (line, vt) = run(
        pictures::Answers {
            cell_report: true,
            sixel: true,
            ..Default::default()
        },
        none.clone(),
    );
    assert_eq!(line, "pictures: iterm2 (ReportCellSize answered)");
    assert!(!vt.images[0].sixel);
    let (line, vt) = run(pictures::Answers::default(), none);
    assert_eq!(line, "pictures: blocks (no answer)");
    assert!(vt.images.is_empty() && vt.text().contains('▀'));
    let iterm = pictures::Env {
        term_program: Some("iTerm.app".into()),
        ..Default::default()
    };
    let (line, vt) = run(pictures::Answers::default(), iterm.clone());
    assert_eq!(line, "pictures: iterm2 (TERM_PROGRAM=iTerm.app)");
    assert_eq!(vt.images.len(), 1);
    let herdr = pictures::Env {
        herdr: true,
        ..iterm
    };
    let (line, vt) = run(pictures::Answers::default(), herdr);
    assert_eq!(line, "pictures: blocks (no answer; HC_TERMINAL_ID is set)");
    assert!(vt.images.is_empty());
}

/// Sixel's cell after a resize (10 §8): the smallest each way of the start's answers and the
/// window size now — answered 17 × 37 at start, the window 8 × 16 after a resize: written at
/// 8 × 16, 160 pixels across 20 cells.
#[test]
fn x7_a_sixel_after_a_resize_takes_the_smallest_cell() {
    let (mut b, tape, bytes) = backend_for(Pictures::Sixel, true);
    tape.0.borrow_mut().cell = Some((17, 37));
    let mut win = Pictured::new(Cells::new(5, 3, 20, 8));
    b.enter().unwrap();
    let sent = frame(&mut b, &bytes, &mut win);
    assert!(sent.contains("\"1;1;340;294"), "17 × 37 at start: {sent:?}");
    tape.0.borrow_mut().pixels = Some([70, 24, 560, 384]);
    b.take(&CEvent::Resize(70, 24));
    let sent = frame(&mut b, &bytes, &mut win);
    assert!(sent.contains("\"1;1;160;126"), "8 × 16 after: {sent:?}");
}

/// [`backend`] on `fx` in a 100 × 30 terminal of 8 × 16 cells, `pictures` the owner's: the run
/// ends by SIGTERM once `events` are played, each once the browser has settled.
fn browser_run(fx: &Fx, pictures: Pictures, events: Vec<CEvent>) -> Bytes {
    let (mut b, tape, bytes) = backend(fx, 100, 30, false);
    {
        let mut s = tape.0.borrow_mut();
        s.cell = Some((8, 16));
        s.stop = Some(libc::SIGTERM);
    }
    b.pictures_set = pictures::setting(Some(pictures.word()), None).unwrap();
    assert_eq!(play(&mut b, &tape, fx, events), End::Signal(libc::SIGTERM));
    bytes
}

/// The stream's screen before the terminal was last left (its alternate screen), before the
/// erase that leaving writes where a picture is written into the cells.
fn before_leaving(bytes: &Bytes) -> Vt {
    let text = bytes.text();
    let left = text.rfind(LEAVE).unwrap();
    let end = text[..left].rfind("\x1b[0m\x1b[2J").unwrap_or(left);
    let mut vt = Vt::new(100, 30);
    vt.cell_px = (8, 16);
    vt.feed(&text.as_bytes()[..end]);
    vt
}

/// The cells holding a picture as the stream leaves the alternate screen (all of it, its erase
/// included, up to `LEAVE`).
fn left_holding(bytes: &Bytes) -> Vec<(u16, u16)> {
    let text = bytes.text();
    let mut vt = Vt::new(100, 30);
    vt.cell_px = (8, 16);
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    vt.held()
}

/// X7-draw2 in the browser (10 §8): the bar on a PNG — its preview side written into its cells
/// (inside the side, the right half), on screen at the end, which erases it after it and before
/// the main screen; Enter — the view's picture written over the image window's frame's inside,
/// from its first column, nearly all of it; Esc — the view's cells printed over: none of them
/// holds its picture at the end (the preview still reading then: nothing on screen to erase).
#[test]
fn x7_an_inline_pictures_preview_and_view_in_the_browser() {
    for pictures in [Pictures::Iterm2, Pictures::Sixel] {
        let fx = picture_fixture();
        let bytes = browser_run(&fx, pictures, vec![plain(KeyCode::Down)]);
        let vt = before_leaving(&bytes);
        let preview = vt.images.last().expect("the preview's picture").cells;
        assert!(
            preview.x >= 52 && preview.y >= 2,
            "{pictures:?}: inside the preview side: {preview:?}"
        );
        // Leaving with the picture on screen erases it: held before the erase, after the last
        // picture written; nothing held when the main screen comes back (review round 1: the
        // first print's `CSI 2 J` matched alone before).
        assert!(!vt.held().is_empty(), "{pictures:?}: on screen at the end");
        let text = bytes.text();
        let left = text.rfind(LEAVE).unwrap();
        let last = (text[..left].rfind("\x1bP").into_iter())
            .chain(text[..left].rfind("\x1b]1337;File="))
            .max()
            .unwrap();
        assert!(
            text[last..left].contains("\x1b[0m\x1b[2J"),
            "{pictures:?}: erased after the last picture, before leaving"
        );
        assert_eq!(left_holding(&bytes), [], "{pictures:?}");
        // Enter: the view.
        let fx = picture_fixture();
        let events = vec![plain(KeyCode::Down), plain(KeyCode::Enter)];
        let bytes = browser_run(&fx, pictures, events);
        let vt = before_leaving(&bytes);
        let view = vt.images.last().unwrap().cells;
        assert!(
            view.x == 1 && view.width >= 90,
            "{pictures:?}: the view's inside: {view:?}\n{}",
            vt.text()
        );
        assert!(vt.row(view.y - 1).contains("Image Edit"), "{}", vt.text());
        // Esc: back to the list, the view's cells printed over.
        let fx = picture_fixture();
        let events = vec![
            plain(KeyCode::Down),
            plain(KeyCode::Enter),
            plain(KeyCode::Esc),
        ];
        let bytes = browser_run(&fx, pictures, events);
        let vt = before_leaving(&bytes);
        let k = (vt.images.iter())
            .position(|i| i.cells.width >= 90)
            .expect("the view's picture");
        let held_by_view = vt.held().into_iter().filter(|&(x, y)| {
            vt.image_at(x, y)
                .is_some_and(|i| std::ptr::eq(i, &vt.images[k]))
        });
        assert_eq!(held_by_view.count(), 0, "{pictures:?}:\n{}", vt.text());
        assert!(vt.text().contains("Name"), "the list:\n{}", vt.text());
        // The view's cells printed over by Esc: nothing held when the main screen comes back.
        assert_eq!(left_holding(&bytes), [], "{pictures:?}");
    }
}

/// Half blocks in the browser (10 §8): the bar on a PNG — the preview side's picture is `▀`
/// cells; Enter — the view's frame's inside is; nothing else is written, no escape protocol.
#[test]
fn x7_half_blocks_in_the_browser() {
    let fx = picture_fixture();
    let bytes = browser_run(&fx, Pictures::Blocks, vec![plain(KeyCode::Down)]);
    let vt = before_leaving(&bytes);
    assert!(vt.images.is_empty() && vt.graphics.is_empty());
    let side: Vec<String> = (2..28).map(|y| vt.part(y, 52, 100)).collect();
    assert!(
        side.iter().any(|r| r.contains("▀▀▀▀▀▀▀▀")),
        "the preview's picture in half blocks:\n{}",
        side.join("\n")
    );
    let fx = picture_fixture();
    let events = vec![plain(KeyCode::Down), plain(KeyCode::Enter)];
    let bytes = browser_run(&fx, Pictures::Blocks, events);
    let vt = before_leaving(&bytes);
    let rows: Vec<String> = (0..30).map(|y| vt.row(y)).collect();
    let full = (rows.iter())
        .filter(|r| r.matches('▀').count() >= 90)
        .count();
    assert!(full >= 10, "the view's inside:\n{}", rows.join("\n"));
    assert!(vt.images.is_empty() && vt.graphics.is_empty());
}

/// A test-only screen all in the picture's black — blank cells the colour of the black a picture
/// written into cells is laid on — with a picture region at `at` unless it is `gone`: a picture
/// that goes leaves cells equal to those it was written over.
struct Dark {
    at: Cells,
    gone: bool,
    picture: cells::Picture,
}

impl Window for Dark {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let back = chrome::PALETTE.picture_back;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let grid = cells::Grid::over(ui.max_rect());
                let mut buf = Buffer::empty(grid.all());
                cells::fill(&mut buf, grid.all(), Pen::new(back, back));
                cells::paint(ui.painter(), grid.origin, &buf, None);
                if !self.gone {
                    cells::picture(ui.painter(), grid.origin, self.at, self.picture.clone());
                }
            });
    }

    fn ready(&self) -> bool {
        true
    }
}

/// Sixel's and iTerm2's delete is the cells printed again, whatever they hold (the mutation of
/// that reprint fails here): on a screen all in the picture's black, a picture gone leaves cells
/// equal to the blanks it was written over — the diff alone would print none of them — and still
/// none holds it; moved, none of its old cells does.
#[test]
fn x7_a_picture_gone_from_cells_equal_to_its_blanks_is_still_printed_over() {
    for pictures in [Pictures::Iterm2, Pictures::Sixel] {
        let (mut b, _tape, bytes) = backend_for(pictures, true);
        let mut win = Dark {
            at: Cells::new(5, 3, 20, 8),
            gone: false,
            picture: four_by_four(),
        };
        b.enter().unwrap();
        b.pass(&mut win, vec![]).unwrap();
        b.draw().unwrap();
        assert_eq!(screen(&bytes, 60, 20).held(), cells_of(win.at));
        win.at = Cells::new(9, 4, 20, 8);
        b.pass(&mut win, vec![]).unwrap();
        b.draw().unwrap();
        assert_eq!(
            screen(&bytes, 60, 20).held(),
            cells_of(win.at),
            "{pictures:?}: moved, its old cells printed over"
        );
        win.gone = true;
        b.pass(&mut win, vec![]).unwrap();
        b.draw().unwrap();
        assert_eq!(screen(&bytes, 60, 20).held(), [], "{pictures:?}: gone");
    }
}
