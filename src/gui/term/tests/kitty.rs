//! TP-kitty (10 §8, §14): a picture drawn through kitty's graphics protocol, through the
//! backend's bytes in the strict [`Vt`] — the probe's graphics answers on a pty (TP-1's kitty
//! rows), the pick reaching the backend, the composition (a picture region whole or covered by
//! a cell layer or an egui dialog, moved, gone), and leaving (TL-1: the end, a signal, a panic,
//! the in-process switch).

use super::*;
use crate::config::Pictures;
use crate::gui::image::CROP_IN_THE_WINDOW;

/// A test-only screen: a frame of cells over its grid and, inside it at `at` (cells of the
/// grid), a picture region carrying a 640 × 320 picture (`gone`: none); `over`: a dialog of cells
/// at those cells, on a layer of its own above the screen's; `modal`: an egui dialog, not cells,
/// over the middle; `panic_at`: the pass that panics.
pub(in crate::gui::term) struct Pictured {
    pub at: Cells,
    pub gone: bool,
    pub over: Option<Cells>,
    pub modal: bool,
    pub panic_at: Option<usize>,
    pub passes: usize,
    pub picture: cells::Picture,
}

impl Pictured {
    pub fn new(at: Cells) -> Pictured {
        // Larger than every region of these tests at their cells' sizes, so it is sent at the
        // region's pixels: `s=` and `v=` say the cell's size.
        let pixels =
            image::RgbaImage::from_fn(640, 320, |x, y| image::Rgba([x as u8, y as u8, 30, 255]));
        Pictured {
            at,
            gone: false,
            over: None,
            modal: false,
            panic_at: None,
            passes: 0,
            picture: cells::Picture {
                key: 0x7e57,
                pixels: Arc::new(pixels),
            },
        }
    }
}

impl Window for Pictured {
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.passes += 1;
        if self.panic_at == Some(self.passes) {
            panic!("a test's panic in a pass");
        }
        let p = chrome::PALETTE;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let grid = cells::Grid::over(ui.max_rect());
                let mut buf = Buffer::empty(grid.all());
                cells::frame(&mut buf, grid.all(), "Image Edit", false);
                cells::paint(ui.painter(), grid.origin, &buf, None);
                if !self.gone {
                    cells::picture(ui.painter(), grid.origin, self.at, self.picture.clone());
                }
            });
        if let Some(r) = self.over {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("tp-over"));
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
        if self.modal {
            egui::Modal::new(egui::Id::unique("tp-modal")).show(ui.ctx(), |ui| {
                ui.set_width(200.0);
                ui.label("an egui dialog over the picture");
            });
        }
    }

    fn ready(&self) -> bool {
        true
    }
}

/// A backend on a scripted 60 × 20 terminal that answers kitty's graphics query `OK` and says its
/// cell is 10 × 20 pixels.
pub(in crate::gui::term) fn kitty_backend() -> (Backend<Tape, Bytes>, Tape, Bytes) {
    let tape = Tape::default();
    {
        let mut s = tape.0.borrow_mut();
        s.size = (60, 20);
        s.graphics = true;
        s.cell = Some((10, 20));
    }
    let bytes = Bytes::default();
    let b = Backend::new(tape.clone(), bytes.clone(), skin(), true);
    (b, tape, bytes)
}

/// One pass of `win` and its screen printed: the bytes it wrote.
fn frame(b: &mut Backend<Tape, Bytes>, bytes: &Bytes, win: &mut Pictured) -> String {
    let from = bytes.0.borrow().len();
    b.pass(win, vec![]).unwrap();
    b.draw().unwrap();
    let all = bytes.text();
    all[from..].to_string()
}

/// The graphics commands of the whole stream in `bytes` from byte `from` on, with the cursor's
/// cell each came at (the strict [`Vt`] fed all of it).
fn graphics_from(bytes: &Bytes, cols: u16, rows: u16, from: usize) -> Vec<Graphic> {
    let mut vt = Vt::new(cols, rows);
    let all = bytes.0.borrow().clone();
    vt.feed(&all[..from]);
    let before = vt.graphics.len();
    vt.feed(&all[from..]);
    vt.graphics[before..].to_vec()
}

/// The actions of `g`: `t` a transmit's first chunk, `p` a place, `d` / `D` a delete of a
/// placement / of an image, `A` all; a transmit's later chunks left out.
fn actions(g: &[Graphic]) -> Vec<String> {
    (g.iter())
        .filter(|g| !g.action().is_empty())
        .map(|g| match (g.action(), g.get("d")) {
            ("d", Some("i")) => "d".to_string(),
            ("d", Some("I")) => "D".to_string(),
            ("d", Some("A")) => "A".to_string(),
            (a, _) => a.to_string(),
        })
        .collect()
}

/// TP-1's kitty rows on a pty (10 §8): a terminal that answers the graphics query `OK` and its
/// cell's size `CSI 6;25;14t` among the probe's answers is read so — kitty's graphics, a 14 × 25
/// cell; one that answers the rest but not the query, or the query with an error, is no kitty;
/// one that answers nothing leaves no size.
#[test]
fn tp1_the_probe_reads_kittys_ok_and_the_cells_size() {
    let ok = "\x1b_Gi=31;OK\x1b\\";
    let refused = "\x1b_Gi=31;EINVAL:unknown format\x1b\\";
    let cases = [
        (
            format!("\x1b[1;2R\x1b[?0u{ok}\x1b[6;25;14t\x1b[?62;22c"),
            true,
            Some((14, 25)),
        ),
        ("\x1b[1;2R\x1b[?62;22c".to_string(), false, None),
        (
            format!("\x1b[1;2R{refused}\x1b[6;16;8t\x1b[?62;22c"),
            false,
            Some((8, 16)),
        ),
        // The answers in another order, a key typed among them: read all the same.
        (format!("\x1b[1;2Rq{ok}\x1b[?62;22c"), true, None),
    ];
    for (reply, graphics, cell) in cases {
        let (master, slave) = pty();
        // SAFETY: the slave this test opened; a zeroed termios is overwritten by tcgetattr.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(slave, &mut t), 0);
            libc::cfmakeraw(&mut t);
            assert_eq!(libc::tcsetattr(slave, libc::TCSANOW, &t), 0);
        }
        let answer = reply.clone();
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
            // SAFETY: writes a live buffer to the master this test opened.
            unsafe { libc::write(master, answer.as_ptr().cast(), answer.len()) };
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
            asked.contains(pictures::QUERY),
            "the query asked: {asked:?}"
        );
        assert!(
            asked.ends_with(&format!(
                "{}\x1b[16t\x1b[>q\x1b]1337;ReportCellSize\x1b\\\x1b[c",
                pictures::QUERY
            )),
            "the query, the size, XTVERSION and iTerm2's cell size before the attributes \
             (X7-draw2 added the last two): {asked:?}"
        );
        assert_eq!(probed.pictures.kitty, graphics, "{reply:?}");
        assert_eq!(probed.pictures.cell, cell, "{reply:?}");
    }
    assert!(
        pictures::QUERY.contains(&format!("i={},", pictures::QUERY_ID)),
        "the query's id is the one its answer is read by"
    );
}

/// The pick reaches the backend: the terminal's `OK` is kitty at its 10 × 20 cell (`s=` and
/// `v=` are the region's cells times it) and the help's line says so; `SOPEN_PICTURES=none`
/// over it draws nothing; no answer is none; the winsize's pixels give the cell where the
/// terminal does not.
#[test]
fn tp1_the_pick_and_the_cells_size_reach_the_backend() {
    let at = Cells::new(5, 3, 20, 8);
    let (mut b, _tape, bytes) = kitty_backend();
    b.enter().unwrap();
    let sent = frame(&mut b, &bytes, &mut Pictured::new(at));
    assert!(
        sent.contains("a=t,f=32,s=200,v=160,o=z"),
        "20 × 8 cells of 10 × 20: {sent:?}"
    );
    assert_eq!(
        b.pick.map(|p| p.line()).as_deref(),
        Some("pictures: kitty (answered)")
    );
    crate::gui::help::open(&b.ctx, crate::gui::help::for_window(&[]));
    let page = crate::gui::help::carried(&b.ctx);
    assert!(
        format!("{page:?}").contains("pictures: kitty (answered)"),
        "{page:?}"
    );
    // SOPEN_PICTURES=none over the answer.
    let (mut b, _tape, bytes) = kitty_backend();
    b.pictures_set = pictures::setting(Some("none"), None).unwrap();
    b.enter().unwrap();
    let sent = frame(&mut b, &bytes, &mut Pictured::new(at));
    assert!(!sent.contains("\x1b_G"), "nothing drawn: {sent:?}");
    assert!(sent.contains(" picture "), "the stand-in, titled: {sent:?}");
    // No answer: half blocks since X7-draw2 (none before) — no kitty command either way.
    let (mut b, tape, bytes) = kitty_backend();
    tape.0.borrow_mut().graphics = false;
    b.enter().unwrap();
    assert!(!frame(&mut b, &bytes, &mut Pictured::new(at)).contains("\x1b_G"));
    assert_eq!(b.pick.unwrap().pictures, Pictures::Blocks);
    // SOPEN_PICTURES=kitty with no answer, the cell from the winsize: 600 × 400 pixels over 60
    // × 20 cells.
    let (mut b, tape, bytes) = kitty_backend();
    {
        let mut s = tape.0.borrow_mut();
        (s.graphics, s.cell, s.pixels) = (false, None, Some([60, 20, 600, 400]));
    }
    b.pictures_set = pictures::setting(Some("kitty"), None).unwrap();
    b.enter().unwrap();
    let sent = frame(&mut b, &bytes, &mut Pictured::new(at));
    assert!(
        sent.contains("s=200,v=160"),
        "10 × 20 from the winsize: {sent:?}"
    );
}

/// The composition (10 §8): a picture region → one transmit and one place at its top-left cell;
/// the same screen again → no bytes for it; a dialog of cells over part of it → its placement
/// deleted before the dialog's cells; the dialog gone → placed again, not sent again; moved →
/// placed at its new cell; gone → freed; the terminal left → every picture deleted before it is.
#[test]
fn tp_kitty_sent_once_placed_when_moved_deleted_under_a_cell_layer_and_when_gone() {
    let at = Cells::new(5, 3, 20, 8);
    let (mut b, _tape, bytes) = kitty_backend();
    let mut win = Pictured::new(at);
    b.enter().unwrap();
    let from = bytes.0.borrow().len();
    frame(&mut b, &bytes, &mut win);
    let g = graphics_from(&bytes, 60, 20, from);
    assert_eq!(actions(&g), ["t", "p"], "{g:?}");
    let place = &g.iter().find(|g| g.action() == "p").unwrap();
    assert_eq!(place.at, (5, 3), "at its top-left cell");
    assert_eq!((place.get("c"), place.get("r")), (Some("20"), Some("8")));
    assert_eq!(place.get("C"), Some("1"), "the cursor stays");
    // Again: nothing.
    assert_eq!(frame(&mut b, &bytes, &mut win), "", "no change, no bytes");
    // A dialog of cells over part of it.
    win.over = Some(Cells::new(20, 8, 20, 6));
    let from = bytes.0.borrow().len();
    let printed = frame(&mut b, &bytes, &mut win);
    let g = graphics_from(&bytes, 60, 20, from);
    assert_eq!(actions(&g), ["d"], "{g:?}");
    let (deleted, dialog) = (
        printed.find("\x1b_G").unwrap(),
        printed.find("a dialog").unwrap(),
    );
    assert!(
        deleted < dialog,
        "deleted before the dialog's cells: {printed:?}"
    );
    // The dialog gone: placed again, not sent.
    win.over = None;
    let from = bytes.0.borrow().len();
    frame(&mut b, &bytes, &mut win);
    assert_eq!(actions(&graphics_from(&bytes, 60, 20, from)), ["p"]);
    // Moved two rows down (a scroll): placed at its new cell.
    win.at = Cells::new(5, 5, 20, 8);
    let from = bytes.0.borrow().len();
    frame(&mut b, &bytes, &mut win);
    let g = graphics_from(&bytes, 60, 20, from);
    assert_eq!(actions(&g), ["p"]);
    assert_eq!(g[0].at, (5, 5), "at the new cell");
    // Gone: freed.
    win.gone = true;
    let from = bytes.0.borrow().len();
    frame(&mut b, &bytes, &mut win);
    assert_eq!(actions(&graphics_from(&bytes, 60, 20, from)), ["D"]);
    // Back, then the terminal left: every picture deleted before it is.
    win.gone = false;
    frame(&mut b, &bytes, &mut win);
    let from = bytes.0.borrow().len();
    b.leave();
    let left = bytes.text()[from..].to_string();
    let all = left.find(pictures::DELETE_ALL).expect("all deleted");
    assert!(all < left.find(LEAVE).unwrap(), "{left:?}");
    assert!(
        left.starts_with("\x1b_Ga=d,d=I,"),
        "each sent one freed first: {left:?}"
    );
}

/// A whole reprint (a resize) deletes every picture before its `CSI 2 J`, then sends and places
/// it again at the new size.
#[test]
fn tp_kitty_a_resize_deletes_then_sends_again() {
    let (mut b, _tape, bytes) = kitty_backend();
    let mut win = Pictured::new(Cells::new(5, 3, 20, 8));
    b.enter().unwrap();
    frame(&mut b, &bytes, &mut win);
    b.take(&CEvent::Resize(70, 24));
    win.at = Cells::new(5, 3, 30, 10);
    let printed = frame(&mut b, &bytes, &mut win);
    let (freed, cleared) = (
        printed.find("a=d,d=I").unwrap(),
        printed.find("\x1b[2J").unwrap(),
    );
    assert!(freed < cleared, "{printed:?}");
    assert!(printed.contains("a=t,f=32,s=300,v=200"), "{printed:?}");
}

/// An egui dialog (not cells: the image window's close prompt, its Save As) over the picture:
/// the terminal's box for it covers the picture, which is deleted — never drawn over the box.
#[test]
fn tp_kitty_an_egui_dialog_over_the_picture_deletes_it() {
    let (mut b, _tape, bytes) = kitty_backend();
    let mut win = Pictured::new(Cells::new(2, 2, 56, 15));
    b.enter().unwrap();
    frame(&mut b, &bytes, &mut win);
    win.modal = true;
    let from = bytes.0.borrow().len();
    frame(&mut b, &bytes, &mut win);
    frame(&mut b, &bytes, &mut win);
    let g = graphics_from(&bytes, 60, 20, from);
    assert_eq!(actions(&g), ["d"], "deleted under the dialog's box: {g:?}");
    let screen = b.screen();
    assert!(!screen.pictures[0].whole, "not whole under it");
    let text = cells_text(&screen, None);
    assert!(
        text.contains("a dialog the terminal does not draw yet"),
        "its line:\n{text}"
    );
}

/// TL-1's pictures (10 §14): the terminal left by a signal and by a panic in a pass deletes every
/// picture before the alternate screen is left, as the end does.
#[test]
fn tl1_a_signal_or_a_panic_deletes_every_picture_before_leaving() {
    for panic in [false, true] {
        let (mut b, tape, bytes) = kitty_backend();
        let mut win = Pictured::new(Cells::new(5, 3, 20, 8));
        match panic {
            true => win.panic_at = Some(4),
            false => {
                let mut s = tape.0.borrow_mut();
                s.events
                    .extend([plain(KeyCode::Down), plain(KeyCode::Down)]);
                s.stop = Some(libc::SIGTERM);
            }
        }
        if panic {
            tape.0
                .borrow_mut()
                .events
                .extend((0..6).map(|_| plain(KeyCode::Down)));
        }
        let mut no_switch =
            |_: &mut Backend<Tape, Bytes>| -> io::Result<Option<String>> { Ok(None) };
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            b.run(&mut win, &mut no_switch)
        }));
        match panic {
            true => assert!(ran.is_err(), "the panic goes on"),
            false => assert_eq!(ran.unwrap().unwrap(), End::Signal(libc::SIGTERM)),
        }
        let all = bytes.text();
        let placed = all.find("a=p,").expect("drawn before");
        let deleted = all.rfind(pictures::DELETE_ALL).expect("deleted");
        assert!(
            placed < deleted && deleted < all.rfind(LEAVE).unwrap(),
            "panic {panic}"
        );
        left_as_found(&bytes, &tape);
    }
}

/// The browser on a folder holding one picture, `pic.png` (48 × 32): `..`, then it.
pub(super) fn picture_fixture() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("pictures");
    std::fs::create_dir_all(&root).unwrap();
    let png = image::RgbImage::from_fn(48, 32, |x, y| image::Rgb([x as u8 * 5, y as u8 * 7, 90]));
    png.save(root.join("pic.png")).unwrap();
    browser_on(tmp, root)
}

/// The browser on a folder holding one animated GIF, `anim.gif` (6 × 6, two frames): read-only.
fn animated_fixture() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("pictures");
    std::fs::create_dir_all(&root).unwrap();
    let mut anim = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut anim);
        for shade in [10u8, 200] {
            let frame = image::RgbaImage::from_pixel(6, 6, image::Rgba([shade, 0, 0, 255]));
            enc.encode_frame(image::Frame::new(frame)).unwrap();
        }
    }
    std::fs::write(root.join("anim.gif"), anim).unwrap();
    browser_on(tmp, root)
}

/// The browser on `root`, inside `tmp`.
pub(super) fn browser_on(tmp: tempfile::TempDir, root: std::path::PathBuf) -> Fx {
    let root = root.to_str().unwrap().to_string();
    let connect: Connect = Arc::new(|| Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>));
    let launch: Launch = Arc::new(|abs: &str, _| Ok(format!("opened {abs}")));
    let b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect,
        label: None,
        destination: None,
        abs: root.clone(),
        cache: tmp.path().join("cache"),
        state_dir: tmp.path().join("state"),
        launch,
        git: None,
    });
    Fx {
        _tmp: tmp,
        root,
        b: Rc::new(RefCell::new(b)),
    }
}

/// [`backend`] on `fx` in a 100 × 30 terminal that answers kitty's graphics query `OK`, its cell
/// 8 × 16: the run ends by SIGTERM once `events` are played, each once the browser has settled.
pub(super) fn picture_run(fx: &Fx, events: Vec<CEvent>) -> (Backend<Tape, Bytes>, Tape, Bytes) {
    picture_run_at(fx, (100, 30), events)
}

/// [`picture_run`] in a terminal of `cols` × `rows`.
pub(super) fn picture_run_at(
    fx: &Fx,
    (cols, rows): (u16, u16),
    events: Vec<CEvent>,
) -> (Backend<Tape, Bytes>, Tape, Bytes) {
    let (mut b, tape, bytes) = backend(fx, cols, rows, false);
    {
        let mut s = tape.0.borrow_mut();
        s.graphics = true;
        s.cell = Some((8, 16));
        s.stop = Some(libc::SIGTERM);
    }
    assert_eq!(play(&mut b, &tape, fx, events), End::Signal(libc::SIGTERM));
    (b, tape, bytes)
}

/// TP-kitty in the browser (10 §8, X6-preview's and X6-image's image part): the bar on a PNG —
/// its preview side in cells, the picture sent once and placed inside the side; Enter — the
/// preview's picture freed, the view's sent and placed filling the image window's frame, under
/// the row `crop and pixelize: F12 in the window`, the image window's status row in cells
/// under it; Esc — the view's picture freed before the preview's is placed again.
#[test]
fn tp_kitty_a_pictures_preview_and_view_in_the_browser() {
    let fx = picture_fixture();
    let (_b, _tape, bytes) = picture_run(&fx, vec![plain(KeyCode::Down)]);
    let g = graphics_from(&bytes, 100, 30, 0);
    assert_eq!(
        actions(&g),
        ["t", "p", "D", "A"],
        "sent, placed, all deleted at the end: {g:?}"
    );
    let place = g.iter().find(|g| g.action() == "p").unwrap();
    assert!(
        place.at.0 >= 52 && place.at.1 >= 2,
        "inside the preview side: {place:?}"
    );
    let text = bytes.text();
    let mut vt = Vt::new(100, 30);
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    let side = vt.part(2, 50, 100);
    assert!(
        side.contains("Image Edit"),
        "the image window's frame in the side: {side:?}"
    );
    // Enter: the view.
    let fx = picture_fixture();
    let (_b, _tape, bytes) = picture_run(&fx, vec![plain(KeyCode::Down), plain(KeyCode::Enter)]);
    let g = graphics_from(&bytes, 100, 30, 0);
    assert_eq!(actions(&g), ["t", "p", "D", "t", "p", "D", "A"], "{g:?}");
    let view = (g.iter()).filter(|g| g.action() == "p").nth(1).unwrap();
    let mut vt = Vt::new(100, 30);
    let text = bytes.text();
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    let screen = vt.text();
    let (x, y) = view.at;
    assert!(
        vt.row(y - 1).contains("Image Edit"),
        "under the frame's title:\n{screen}"
    );
    assert_eq!(x, 1, "from the frame's inside's first cell:\n{screen}");
    assert_eq!(view.get("c"), Some("98"), "the whole inside: {view:?}");
    assert_eq!(vt.row(1).trim(), CROP_IN_THE_WINDOW, "its row:\n{screen}");
    assert!(
        (0..30).any(|r| vt.row(r).trim() == "48×32 PNG"),
        "the image window's status row in cells:\n{screen}"
    );
    assert!(
        screen.contains(" picture "),
        "its stand-in under it:\n{screen}"
    );
    // Esc: back to the list.
    let fx = picture_fixture();
    let events = vec![
        plain(KeyCode::Down),
        plain(KeyCode::Enter),
        plain(KeyCode::Esc),
    ];
    let (_b, _tape, bytes) = picture_run(&fx, events);
    let g = graphics_from(&bytes, 100, 30, 0);
    let acts = actions(&g);
    assert_eq!(&acts[..5], ["t", "p", "D", "t", "p"], "{g:?}");
    // The view's picture freed by Esc itself, before the end deletes everything (the preview
    // placed again after it is the pty test's: `tests/cli.rs`, tp_kitty_…).
    let view = (g.iter()).filter(|g| g.action() == "p").nth(1).unwrap();
    let id = view.get("i").unwrap().to_string();
    let text = bytes.text();
    let freed = text.find(&format!("a=d,d=I,i={id},")).expect("freed");
    let end = text
        .rfind(pictures::DELETE_ALL)
        .expect("all deleted at the end");
    let list = text.rfind("Name").expect("the list printed again");
    assert!(
        freed < list && list < end,
        "freed in Esc's frame, before the list's cells"
    );
}

/// T28 / TL-1's in-process switch (10 §7.2): F12 leaves the terminal — every picture deleted
/// before it is left — and the window it opens paints the picture as ever (no region declared in
/// a window); back in the terminal the picture is sent and placed again.
#[test]
fn tp_kitty_the_in_process_switch_deletes_pictures_and_draws_them_again_after() {
    let fx = picture_fixture();
    let (mut b, tape, bytes) = backend(&fx, 100, 30, false);
    {
        let mut s = tape.0.borrow_mut();
        s.graphics = true;
        s.events
            .extend([plain(KeyCode::Down), plain(KeyCode::F(12))]);
        s.stop = Some(libc::SIGTERM);
    }
    let browser = fx.b.clone();
    let no_host = |_: &mut Backend<Tape, Bytes>, _: &str| -> io::Result<Option<String>> {
        panic!("no HOST here")
    };
    let mut regions_in_window = None;
    let mut switch = |b: &mut Backend<Tape, Bytes>| -> io::Result<Option<String>> {
        to_window(b, &browser, Ok(Place::Here), no_host, |mut switched| {
            let mut drv = Driver::new(800.0, 480.0);
            drv.as_shell();
            drv.until(&mut switched, 20, |w| w.ready());
            drv.idle(&mut switched, 2);
            regions_in_window = Some(cells::regions(&drv.ctx).len());
            Ok(())
        })
    };
    let mut win = Shared(fx.b.clone());
    assert_eq!(
        b.run(&mut win, &mut switch).unwrap(),
        End::Signal(libc::SIGTERM)
    );
    assert_eq!(
        regions_in_window,
        Some(0),
        "the window paints its texture, no region"
    );
    let text = bytes.text();
    let first_leave = text.find(LEAVE).expect("left for the window");
    let deleted = text[..first_leave]
        .rfind(pictures::DELETE_ALL)
        .expect("deleted first");
    assert!(text[..deleted].contains("a=p,"), "it was drawn before");
    let back = &text[first_leave..];
    let (sent, placed) = (
        back.find("a=t,").expect("sent again"),
        back.find("a=p,").expect("placed"),
    );
    assert!(
        back.find(ENTER).unwrap() < sent && sent < placed,
        "after the terminal is back"
    );
}

/// The image window's rows that must be read whole (its read-only reason, notices) are cells in
/// a terminal (TP-kitty), wrapped by cells between the picture and the status row, never a
/// hand-off box: an animated GIF's view says it is read-only in a row of its own.
#[test]
fn tp_kitty_an_images_disclosures_are_rows_of_cells_in_the_terminal() {
    let fx = animated_fixture();
    let (b, _tape, bytes) = picture_run(&fx, vec![plain(KeyCode::Down), plain(KeyCode::Enter)]);
    let text = bytes.text();
    let mut vt = Vt::new(100, 30);
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    let screen = vt.text();
    let row = (0..30)
        .find(|&y| {
            vt.row(y)
                .trim_start()
                .starts_with("read-only: animated GIF")
        })
        .unwrap_or_else(|| panic!("the read-only row:\n{screen}"));
    let status = (0..30)
        .find(|&y| vt.row(y).trim() == "6×6 GIF")
        .expect("the status row");
    assert_eq!(
        row + 1,
        status,
        "right above the status row, as the window lays it:\n{screen}"
    );
    assert_eq!(b.screen().hand_offs, [], "no hand-off box:\n{screen}");
}

/// F1's help in the terminal ends with the pictures in force and where they came from (10 §8):
/// the terminal's one line the window's help has not — the rest of the page the same text in
/// both (T27), here at a size where the whole page shows.
#[test]
fn tp1_the_terminals_help_names_the_pictures_in_force() {
    let fx = fixture(0);
    let (mut drv, mut win) = window(&fx, 100, 60);
    drv.key(&mut win, Key::F1, Modifiers::NONE);
    drv.idle(&mut win, 2);
    let (in_window, _) = receipt_pass(&drv.ctx, &mut win, 100, 60);
    drv.key(&mut win, Key::Escape, Modifiers::NONE);
    drv.idle(&mut win, 2);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cells.txt");
    let (mut b, tape, _bytes) = backend(&fx, 100, 60, false);
    tape.0.borrow_mut().graphics = true;
    b.receipt = Some(Receipt::new(path.clone(), Duration::from_secs(30)));
    b.help_first = true;
    assert_eq!(play(&mut b, &tape, &fx, vec![]), End::Closed);
    let terminal = std::fs::read_to_string(&path).unwrap();
    let line = "pictures: kitty (answered)";
    assert!(terminal.contains(line), "{terminal}");
    assert!(!in_window.contains("pictures:"), "{in_window}");
    // The rest the same: the page's other lines are in both.
    for said in [
        "Keys in the file list",
        "Rename the entry under the bar, in place",
        "⌘ applies in a Mac window",
    ] {
        assert!(
            terminal.contains(said) && in_window.contains(said),
            "{said}"
        );
    }
}

/// A terminal too small for the picture (review round 1): the image window's grid two cells or
/// less either way leaves its frame no inside — the bar on a PNG (its preview side four cells or
/// less) and Enter (its view) draw no region there and nothing panics, at 8 × 7 cells and at
/// a few sizes around it, kitty in force or not.
#[test]
fn tp_kitty_a_tiny_terminal_has_no_picture_and_no_panic() {
    for (cols, rows) in [(8, 7), (8, 30), (100, 7), (10, 9), (9, 8)] {
        for keys in [
            vec![plain(KeyCode::Down)],
            vec![plain(KeyCode::Down), plain(KeyCode::Enter)],
        ] {
            let fx = picture_fixture();
            let enter = keys.len() == 2;
            let (b, _tape, _bytes) = picture_run_at(&fx, (cols, rows), keys);
            assert_eq!(
                fx.b.borrow().viewer_open(),
                enter,
                "{cols}×{rows}: the view open"
            );
            for p in &b.screen().pictures {
                assert!(
                    p.at.width > 0 && p.at.height > 0,
                    "{cols}×{rows}, Enter {enter}: no empty region declared: {p:?}"
                );
            }
        }
    }
}

/// `b`'s passes, `events` with the first, until `done` (asked of `b` after each) — at most
/// [`HANG`], a ceiling for a hang only. `print`: the screen is printed after each pass, as the
/// loop prints it when no input waits; else none is, as when input keeps waiting.
fn passes_until(
    b: &mut Backend<Tape, Bytes>,
    fx: &Fx,
    mut events: Vec<egui::Event>,
    print: bool,
    done: impl Fn(&Backend<Tape, Bytes>) -> bool,
) {
    let mut win = Shared(fx.b.clone());
    let at = Instant::now();
    loop {
        b.pass(&mut win, std::mem::take(&mut events)).unwrap();
        if print {
            b.draw().unwrap();
        }
        if done(b) {
            return;
        }
        assert!(at.elapsed() < HANG, "not done within {HANG:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The ids of the pictures sent in `bytes`, in order.
fn sent_ids(bytes: &Bytes) -> Vec<String> {
    let g = graphics_from(bytes, 100, 30, 0);
    (g.iter())
        .filter(|g| g.action() == "t")
        .map(|g| g.get("i").unwrap_or("").to_string())
        .collect()
}

/// The first pixel of the picture `b`'s last pass declared, if it declared one: whose pixels the
/// screen holds.
fn picture_pixel(b: &Backend<Tape, Bytes>) -> Option<[u8; 4]> {
    let regions = cells::regions(&b.ctx);
    let picture = regions.iter().find_map(|r| r.picture.clone())?;
    Some(picture.pixels.get_pixel(0, 0).0)
}

/// Review round 1: the file under the bar written again with other pixels — the same name, the
/// same size in pixels; the list's Ctrl+R reads the folder again, finds its size and time
/// changed and prepares its preview again — is sent again as a new image, never the old picture
/// placed under its name (each image window's revisions start at 0: the key has its own
/// generation too). Each wait is for what it is about, never for a count or a change seen
/// between two passes (main's run under load, 2026-12-01: a Down played before the folder was
/// listed acted on no row, and the wait for the first picture never ended).
#[test]
fn tp_kitty_a_file_written_again_with_other_pixels_is_sent_again() {
    let fx = picture_fixture();
    let (mut b, tape, bytes) = backend(&fx, 100, 30, false);
    {
        let mut s = tape.0.borrow_mut();
        s.graphics = true;
        s.cell = Some((8, 16));
    }
    b.enter().unwrap();
    // The folder listed first, as `play` waits for the browser to settle before each key: a key
    // played before the listing acts on no row.
    passes_until(&mut b, &fx, vec![], true, |_| fx.b.borrow().ready());
    // The bar on the picture: its preview's pixels on screen, sent.
    let before = [0, 0, 90, 255];
    let down = b.take(&plain(KeyCode::Down)).0;
    passes_until(&mut b, &fx, down, true, |b| {
        fx.b.borrow().ready() && picture_pixel(b) == Some(before) && !sent_ids(&bytes).is_empty()
    });
    let earlier = sent_ids(&bytes);
    let file = std::path::Path::new(&fx.root).join("pic.png");
    let other = image::RgbImage::from_fn(48, 32, |x, y| image::Rgb([250, x as u8, y as u8]));
    other.save(&file).unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    let opened = std::fs::File::options().write(true).open(&file).unwrap();
    opened.set_modified(later).unwrap();
    // Read again, its passes not printed until the new file's pixels are the preview's — as when
    // input keeps waiting (the loop prints only once none does): no frame without the region
    // between, so only the key can tell the two pictures apart.
    let after = [250, 0, 0, 255];
    let reread = b.take(&key(KeyCode::Char('r'), KeyModifiers::CONTROL)).0;
    passes_until(&mut b, &fx, reread, false, |b| {
        fx.b.borrow().ready() && picture_pixel(b) == Some(after)
    });
    b.draw().unwrap();
    let ids = sent_ids(&bytes);
    let new: Vec<&String> = ids[earlier.len()..]
        .iter()
        .filter(|id| !earlier.contains(id))
        .collect();
    assert!(
        !new.is_empty(),
        "the new pixels sent as a new image: {ids:?}"
    );
    let g = graphics_from(&bytes, 100, 30, 0);
    let placed: Vec<&str> = (g.iter())
        .filter(|g| g.action() == "p")
        .filter_map(|g| g.get("i"))
        .collect();
    assert_eq!(
        placed.last(),
        Some(&new[new.len() - 1].as_str()),
        "the new one placed last: {placed:?}"
    );
}

/// Review round 1: a resize reads the cell's size again, the window size's pixels over its cells
/// first — a font made larger in kitty is a resize, and the start's `CSI 16 t` answer is stale
/// then — else the start's answer, else 8 × 16: 10 × 20 answered at start, 16 × 32 by the
/// window size after a resize, the start's again when the window size has no pixels.
#[test]
fn tp_kitty_a_resize_takes_the_cells_size_from_the_window_size_first() {
    let (mut b, tape, bytes) = kitty_backend();
    let at = Cells::new(5, 3, 20, 8);
    let mut win = Pictured::new(at);
    tape.0.borrow_mut().pixels = Some([60, 20, 600, 400]);
    b.enter().unwrap();
    let sent = frame(&mut b, &bytes, &mut win);
    assert!(
        sent.contains("s=200,v=160"),
        "10 × 20 answered at start: {sent:?}"
    );
    tape.0.borrow_mut().pixels = Some([70, 24, 1120, 768]);
    b.take(&CEvent::Resize(70, 24));
    let sent = frame(&mut b, &bytes, &mut win);
    assert!(
        sent.contains("s=320,v=256"),
        "16 × 32 from the window size: {sent:?}"
    );
    tape.0.borrow_mut().pixels = Some([60, 20, 0, 0]);
    b.take(&CEvent::Resize(60, 20));
    let sent = frame(&mut b, &bytes, &mut win);
    assert!(
        sent.contains("s=200,v=160"),
        "the start's answer again: {sent:?}"
    );
    // Nothing answered at start, no pixels: 8 × 16.
    let (mut b, tape, bytes) = kitty_backend();
    tape.0.borrow_mut().cell = None;
    b.enter().unwrap();
    b.take(&CEvent::Resize(61, 20));
    let sent = frame(&mut b, &bytes, &mut win);
    assert!(sent.contains("s=160,v=128"), "8 × 16: {sent:?}");
}
