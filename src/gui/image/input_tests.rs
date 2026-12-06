//! The image window driven by real input events (pointer drags, wheel, keys with modifiers,
//! button clicks) through its `ui` — the wiring the owner uses, not the model directly.
//!
//! The test image encodes its own coordinates (red = x, green = y), so where a crop landed is
//! read from the pixels, independent of the screen ↔ image mapping.

use super::*;
use crate::gui::testkit::{command, key_up, Driver};
use crate::remote::{LocalFs, RemoteFs};
use eframe::egui::{Key, Modifiers, PointerButton};
use image::{GenericImageView, Rgb};

const W: u32 = 240;
const H: u32 = 160;

fn coordinates() -> DynamicImage {
    DynamicImage::ImageRgb8(ImageBuffer::from_fn(W, H, |x, y| {
        Rgb([x as u8, y as u8, 0])
    }))
}

struct Fixture {
    tmp: tempfile::TempDir,
    path: PathBuf,
    win: ImageWindow,
    drv: Driver,
}

fn open() -> Fixture {
    open_sized(1000.0, 700.0)
}

fn open_sized(w: f32, h: f32) -> Fixture {
    let bytes = encode(&coordinates(), ImageFormat::Png, None, None)
        .unwrap()
        .bytes;
    open_bytes("shot.png", bytes, w, h)
}

/// A JPEG of the coordinate image carrying XMP (APP1) and a comment (COM): Save keeps neither.
fn xmp_jpeg() -> Vec<u8> {
    let jpeg = encode(&coordinates(), ImageFormat::Jpeg, None, None)
        .unwrap()
        .bytes;
    let mut out = jpeg[..2].to_vec();
    let xmp = [
        b"http://ns.adobe.com/xap/1.0/\0".as_slice(),
        b"<x:xmpmeta/>",
    ]
    .concat();
    for (marker, data) in [(0xE1u8, xmp), (0xFE, b"a comment".to_vec())] {
        out.extend_from_slice(&[0xFF, marker]);
        out.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&data);
    }
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn open_bytes(name: &str, bytes: Vec<u8>, w: f32, h: f32) -> Fixture {
    open_noticed(name, bytes, w, h, Vec::new())
}

/// As `open` does it, with `notices` (where earlier copies' unsaved edits went).
fn open_noticed(name: &str, bytes: Vec<u8>, w: f32, h: f32, notices: Vec<String>) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(name);
    std::fs::write(&path, &bytes).unwrap();
    let abs = path.to_str().unwrap().to_string();
    let mut fs = LocalFs::new();
    let at = fs.stat(&abs).unwrap();
    let origin = Origin::new(Box::new(fs), None, None, abs, at);
    let file = ImageFile::new(origin, bytes, &tmp.path().join("cache"));
    let doc = Doc::decode(file.original()).unwrap();
    let win = ImageWindow::new(file, doc, Selection::default(), DEFAULT_BLOCK, notices);
    let mut fx = Fixture {
        tmp,
        path,
        win,
        drv: Driver::new(w, h),
    };
    fx.drv.idle(&mut fx.win, 2);
    fx
}

impl Fixture {
    /// Screen position of image pixel `(x, y)` as last drawn.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.win.map.expect("drawn").to_disp(Pos2::new(x, y))
    }

    /// Passes until the image's place on screen stops moving (a panel whose text just changed
    /// resizes over a pass or two, as on screen; how many depends on the fonts).
    fn settle(&mut self) {
        let mut stable = 0;
        for _ in 0..30 {
            let before = self.win.map;
            self.drv.idle(&mut self.win, 1);
            stable = if self.win.map == before {
                stable + 1
            } else {
                0
            };
            if stable >= 3 {
                return;
            }
        }
        panic!("the layout never settled");
    }

    /// A primary-button drag between two image pixels, on a settled layout. The image must not
    /// move under the pointer: checked after the press, after every held move, and after the
    /// release.
    fn select(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.settle();
        let map = self.win.map;
        let (a, b) = (self.at(from.0, from.1), self.at(to.0, to.1));
        let mut step = 0;
        self.drv
            .drag_watching(&mut self.win, PointerButton::Primary, a, b, |w| {
                assert_eq!(
                    w.map, map,
                    "the image moved under the held pointer (step {step})"
                );
                step += 1;
            });
        assert_eq!(
            self.win.map, map,
            "the image stayed put through the release"
        );
    }

    fn rect(&self) -> Option<[u32; 4]> {
        self.win.rect()
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.drv.key(&mut self.win, key, modifiers);
    }
}

#[test]
fn drag_selects_image_pixels_at_fit_zoom_and_c_crops_there() {
    let mut fx = open();
    let map = fx.win.map.unwrap();
    // Fitted: the whole image is on screen, aspect kept, scaled up to the panel.
    assert!((map.disp.width() / map.disp.height() - W as f32 / H as f32).abs() < 0.01);
    assert!(map.scale() > 1.0, "scale {}", map.scale());
    fx.select((40.0, 30.0), (100.0, 80.0));
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]));
    fx.key(Key::C, Modifiers::NONE);
    assert_eq!(fx.win.doc.size(), (60, 50));
    assert_eq!(
        fx.win.doc.img.get_pixel(0, 0).0[..2],
        [40, 30],
        "crop origin"
    );
    assert_eq!(fx.rect(), None, "the rectangle goes with the crop");
}

/// VW-orient: after `R` the picture's frame is the turned one — 80×120 contained afresh — and a
/// rectangle drawn on it lands on the turned pixels: the crop's first pixel is the one the
/// original had near its bottom-left (turned (10, 20) is original (20, 149)).
#[test]
fn after_r_a_drag_selects_the_turned_pixels() {
    let mut fx = open();
    fx.key(Key::R, Modifiers::NONE);
    fx.settle();
    assert_eq!(fx.win.doc.size(), (H, W));
    let map = fx.win.map.unwrap();
    assert!((map.disp.width() / map.disp.height() - H as f32 / W as f32).abs() < 0.01);
    fx.select((10.0, 20.0), (40.0, 60.0));
    assert_eq!(fx.rect(), Some([10, 20, 30, 40]));
    fx.key(Key::C, Modifiers::NONE);
    assert_eq!(fx.win.doc.size(), (30, 40));
    assert_eq!(fx.win.doc.img.get_pixel(0, 0).0[..2], [20, 149]);
    // The rectangle drawn before a turn means other pixels after it: it goes.
    fx.select((0.0, 0.0), (10.0, 10.0));
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(fx.rect(), None);
}

#[test]
fn drag_selects_image_pixels_after_zoom_and_pan() {
    let mut fx = open();
    let fit = fx.win.map.unwrap().scale();
    let centre = fx.at(120.0, 80.0);
    fx.drv.wheel(&mut fx.win, centre, 4.0);
    let zoomed = fx.win.map.unwrap().scale();
    assert!(zoomed > fit * 1.5, "wheel zoomed in: {fit} → {zoomed}");
    // Pan with the secondary button: the image moves with the pointer.
    let before = fx.at(120.0, 80.0);
    fx.drv.drag(
        &mut fx.win,
        PointerButton::Secondary,
        centre,
        centre + Vec2::new(-150.0, -90.0),
    );
    let after = fx.at(120.0, 80.0);
    assert!(
        (after - before - Vec2::new(-150.0, -90.0)).length() < 2.0,
        "{before:?} → {after:?}"
    );
    assert_eq!(fx.rect(), None, "panning does not select");
    fx.select((130.0, 90.0), (150.0, 104.0));
    assert_eq!(fx.rect(), Some([130, 90, 20, 14]));
    fx.key(Key::C, Modifiers::NONE);
    assert_eq!(fx.win.doc.size(), (20, 14));
    assert_eq!(fx.win.doc.img.get_pixel(0, 0).0[..2], [130, 90]);
}

#[test]
fn p_pixelizes_inside_only_and_undo_redo_keys_work() {
    let mut fx = open();
    fx.drv.frame(&mut fx.win, Vec::new(), Modifiers::NONE);
    fx.select((32.0, 32.0), (96.0, 96.0));
    fx.key(Key::P, Modifiers::NONE);
    let img = &fx.win.doc.img;
    // One 16 px cell (32..48) is a single colour, its mean (39.5 rounds to 40); outside the
    // rectangle is as before.
    assert_eq!(img.get_pixel(32, 32), img.get_pixel(47, 47));
    assert_eq!(img.get_pixel(32, 32).0[..2], [40, 40], "mean of 32..=47");
    assert_eq!(img.get_pixel(31, 31).0[..2], [31, 31]);
    assert_eq!(img.get_pixel(96, 96).0[..2], [96, 96]);
    fx.key(Key::Z, command(false));
    assert_eq!(fx.win.doc.img.get_pixel(32, 32).0[..2], [32, 32], "undone");
    fx.key(Key::Z, command(true));
    assert_eq!(fx.win.doc.img.get_pixel(33, 33).0[..2], [40, 40], "redone");
}

#[test]
fn escape_clears_and_a_handle_drag_resizes() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    // The south-east handle sits on the corner; dragging it moves only that corner.
    let corner = fx.at(100.0, 80.0);
    let target = fx.at(120.0, 90.0);
    fx.drv
        .drag(&mut fx.win, PointerButton::Primary, corner, target);
    assert_eq!(fx.rect(), Some([40, 30, 80, 60]));
    // Dragging the inside moves the rectangle, keeping its size.
    let inside = fx.at(60.0, 50.0);
    let moved = fx.at(70.0, 55.0);
    fx.drv
        .drag(&mut fx.win, PointerButton::Primary, inside, moved);
    assert_eq!(fx.rect(), Some([50, 35, 80, 60]));
    fx.key(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.rect(), None);
}

/// The black margin beside the image is the rectangle's outside, as the media window's (both
/// take the frame's whole inside, F-click-slop): with a rectangle up, a drag from the margin
/// left of the image draws a new one from the edge, the press clamped onto the image; a click on
/// the margin right of it, past the handles' reach, clears the rectangle.
#[test]
fn the_margin_beside_the_image_starts_a_rectangle_from_its_edge_and_a_click_there_clears_it() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]));
    let disp = fx.win.map.expect("drawn").disp;
    let left = Pos2::new(disp.left() - 3.0, fx.at(0.0, 50.0).y);
    let to = fx.at(30.0, 100.0);
    fx.drv.drag(&mut fx.win, PointerButton::Primary, left, to);
    assert_eq!(fx.rect(), Some([0, 50, 30, 50]), "from the left edge");
    let right = Pos2::new(disp.right() + 3.0, fx.at(0.0, 80.0).y);
    fx.drv.click(&mut fx.win, right);
    assert_eq!(fx.rect(), None, "a click on the margin clears it");
}

/// The save the last input started has finished. A small save can finish within the passes
/// that delivered the key or click, so "started" is the job running or its result already in.
fn wait_for_save(fx: &mut Fixture) {
    assert!(
        fx.win.saving_or_queued() || fx.win.status.text.starts_with("saved "),
        "no save started: {}",
        fx.win.status.text
    );
    fx.drv.until(&mut fx.win, 20, |w| !w.saving_or_queued());
}

#[test]
fn save_button_and_command_s_save_to_disk() {
    let mut fx = open();
    let original = std::fs::read(&fx.path).unwrap();
    fx.select((0.0, 0.0), (120.0, 80.0));
    fx.key(Key::C, Modifiers::NONE);
    fx.drv.idle(&mut fx.win, 1);
    // The toolbar's Save, the highest: the F-key row's 5Save (cells) reads `Save` too.
    let save = (fx.drv.texts().into_iter())
        .filter(|(_, _, t)| t == "Save")
        .map(|(r, _, _)| r)
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .expect("the toolbar's Save");
    let row = fx.drv.find_text("Exit").expect("the F-key row");
    assert!(
        save.bottom() <= row.top(),
        "the toolbar's, not the F-key row's"
    );
    fx.drv.click(&mut fx.win, save.center());
    wait_for_save(&mut fx);
    assert!(
        fx.win.status.text.starts_with("saved "),
        "{}",
        fx.win.status.text
    );
    let saved = image::load_from_memory(&std::fs::read(&fx.path).unwrap()).unwrap();
    assert_eq!((saved.width(), saved.height()), (120, 80));
    assert!(!fx.win.doc.dirty());
    // Cmd/Ctrl+S after another edit saves again over our own write.
    fx.select((10.0, 10.0), (60.0, 40.0));
    fx.key(Key::C, Modifiers::NONE);
    fx.key(Key::S, command(false));
    wait_for_save(&mut fx);
    let saved = image::load_from_memory(&std::fs::read(&fx.path).unwrap()).unwrap();
    assert_eq!((saved.width(), saved.height()), (50, 30));
    assert_eq!(saved.get_pixel(0, 0).0[..2], [10, 10]);
    // The original was backed up (once) before the first overwrite.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                out.extend(files(&p));
            } else {
                out.push(p);
            }
        }
        out
    }
    let backups = files(&crate::cache::backup_root(&fx.tmp.path().join("cache")));
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(std::fs::read(&backups[0]).unwrap(), original);
}

/// The image must not move under the pointer while a rectangle is drawn. On a narrow window
/// with a long status line, the "rect …" readout that appears with the rectangle wrapped the
/// status bar onto a second line mid-drag, so the image shifted up and the rectangle landed on
/// other pixels than the ones under the pointer (seen on Linux, 2026-11-16).
#[test]
fn image_stays_put_while_a_rectangle_is_drawn_next_to_a_long_status() {
    let mut fx = open_sized(640.0, 480.0);
    fx.settle();
    let quiet = fx.win.map;
    // However long the status and whatever the readouts, the status bar keeps one line.
    fx.win.status = Status::info(format!(
        "saved {} · original backed up at {}",
        "/a/rather/long/path".repeat(4),
        "/the/backup/path".repeat(4)
    ));
    fx.select((10.0, 10.0), (60.0, 40.0));
    assert_eq!(fx.rect(), Some([10, 10, 50, 30]));
    fx.settle();
    assert_eq!(fx.win.map, quiet, "the status bar changed height");
}

/// What Save will not keep is never cut off: on a 420 px window with a long disclosure the
/// whole text is laid out (its own row, wrapping), and that row does not move the image while a
/// rectangle is drawn. After Save, the result's "not kept" lands in that row too, whole, and the
/// one-line status says only "saved …".
#[test]
fn loss_disclosure_is_shown_whole_on_a_narrow_window_and_the_image_stays_put() {
    let mut fx = open_bytes("x.jpg", xmp_jpeg(), 420.0, 560.0);
    fx.win.doc.lost.push(
        "ICC profile not kept: a long reason that will not fit on one line of a narrow window"
            .to_string(),
    );
    fx.settle();
    let line = fx.win.doc.not_kept_line().unwrap();
    assert!(
        line.starts_with("Save will not keep: XMP, comment"),
        "{line}"
    );
    assert!(fx.drv.find_text(&line).is_some(), "shown whole: {line}");
    let quiet = fx.win.map;
    fx.select((10.0, 10.0), (60.0, 40.0)); // asserts the image stayed put during the drag
    fx.settle();
    assert_eq!(fx.win.map, quiet, "the image moved");
    assert_eq!(fx.rect(), Some([10, 10, 50, 30]));

    fx.key(Key::P, Modifiers::NONE);
    fx.key(Key::S, command(false));
    wait_for_save(&mut fx);
    fx.settle();
    assert!(
        fx.win.status.text.starts_with("saved "),
        "{}",
        fx.win.status.text
    );
    assert!(
        !fx.win.status.text.contains("not kept"),
        "{}",
        fx.win.status.text
    );
    assert!(
        fx.drv.find_text("not kept: XMP, comment").is_some(),
        "the save result's disclosure is shown whole"
    );
}

/// A save result that lands while the button is held: the picture stays put (its disclosure row
/// would shrink the picture's panel) until the rectangle is let go; then the row appears, whole.
#[test]
fn a_save_result_landing_mid_drag_waits_for_the_release() {
    let mut fx = open();
    fx.settle();
    let map = fx.win.map;
    let note = "not kept: XMP, comment".to_string();
    // The result is handed in by the test, so it lands exactly while the button is down.
    let (tx, rx) = mpsc::channel();
    fx.win.job = Some(Job {
        kind: JobKind::Save { close_after: false },
        rev: fx.win.doc.rev(),
        rx,
    });
    let (a, b) = (fx.at(10.0, 10.0), fx.at(90.0, 60.0));
    fx.drv.move_to(&mut fx.win, a);
    fx.drv.press(&mut fx.win, PointerButton::Primary);
    fx.drv.move_to(&mut fx.win, b);
    assert!(fx.win.sel.dragging());
    tx.send(Ok(JobDone::Saved(Saved::Written {
        remote: "box:/shot.png".to_string(),
        backup: PathBuf::from("/backup/shot.png"),
        notes: Vec::new(),
        not_kept: vec![note.clone()],
    })))
    .unwrap();
    for pass in 0..5 {
        fx.drv.idle(&mut fx.win, 1);
        assert_eq!(
            fx.win.map, map,
            "the image moved under the held pointer ({pass})"
        );
    }
    assert!(
        fx.win.job.is_none(),
        "the result was taken while the button was held"
    );
    assert!(
        fx.win.status.text.starts_with("saved "),
        "{}",
        fx.win.status.text
    );
    assert!(
        fx.drv.find_text(&note).is_none(),
        "not while the button is held"
    );
    fx.drv.release(&mut fx.win, PointerButton::Primary);
    fx.settle();
    assert!(
        fx.drv.find_text(&note).is_some(),
        "shown whole after the release"
    );
    assert_eq!(fx.rect(), Some([10, 10, 80, 50]));
}

/// The busy spinner never moves the image: with a save running the image sits where it sits
/// with none, at every width — including 637–664 px, where a spinner in the toolbar used to wrap
/// it onto a second line (640 px is the default width for any image up to 640 px). It is in the
/// status bar now, which it must not make taller.
#[test]
fn a_running_save_never_moves_the_image_at_any_width() {
    let mut moved = Vec::new();
    for w in (600..=700).chain((480..=1400).step_by(20)) {
        let mut fx = open_sized(w as f32, 700.0);
        fx.settle();
        let idle = fx.win.map;
        let (_tx, rx) = mpsc::channel();
        fx.win.job = Some(Job {
            kind: JobKind::SaveCopy { close_after: false },
            rev: fx.win.doc.rev(),
            rx,
        });
        fx.settle();
        if fx.win.map != idle {
            moved.push(w);
        }
    }
    assert!(moved.is_empty(), "the image moved at widths {moved:?}");
}

/// The toolbar is one row tall wherever its buttons fit on one row: nothing hidden while idle
/// wraps alone onto a second, empty-looking row (the save spinner's reserved slot did, just
/// past the widths where "Save copy" fits — 640 px, the default width for any image up to
/// 640 px, among them).
#[test]
fn the_toolbar_is_one_row_tall_wherever_its_buttons_fit_on_one() {
    // A short window fits the picture by height, so its top is the toolbar's bottom edge.
    let measure = |w: f32| {
        let mut fx = open_sized(w, 300.0);
        fx.settle();
        let disp = fx.win.map.expect("drawn").disp;
        assert!(
            disp.left() > 1.0,
            "fitted by width at {w} px, not by height"
        );
        let row = |label: &str| {
            fx.drv
                .find_text(label)
                .unwrap_or_else(|| panic!("no {label:?} on screen at {w} px"))
                .center()
                .y
        };
        let one_line = (row("Crop  C") - row("Save copy")).abs() < 0.5;
        (disp.top(), one_line)
    };
    // Wide enough for anything to fit on one row.
    let (one_row, one_line) = measure(3000.0);
    assert!(one_line);
    let (mut fits, mut taller) = (Vec::new(), Vec::new());
    for w in (600..=700).chain((480..=1400).step_by(20)) {
        let (top, one_line) = measure(w as f32);
        if one_line {
            fits.push(w);
            if (top - one_row).abs() > 0.5 {
                taller.push(w);
            }
        }
    }
    assert!(
        fits.contains(&640) && fits.contains(&1280),
        "the buttons fit on one row only at {fits:?}"
    );
    assert!(
        taller.is_empty(),
        "the toolbar is more than one row tall at widths {taller:?}"
    );
}

/// While a save runs, its spinner turns in the status bar, just before its "saving…" and on its
/// line; at rest none is painted there.
#[test]
fn a_running_save_spins_beside_its_status() {
    let text = "saving a copy…";
    // The status text, and the arcs painted just before it on its line (within a spacing and a
    // spinner's width: where on its circle the arc is depends on the time).
    let status = |fx: &Fixture| {
        let at = fx.drv.find_text(text).expect("status shown");
        let arcs: Vec<Rect> = fx
            .drv
            .strokes()
            .into_iter()
            .filter(|r| r.right() <= at.left() && r.left() >= at.left() - 30.0)
            .filter(|r| r.max.y >= at.min.y && r.min.y <= at.max.y)
            .collect();
        (at, arcs)
    };
    let mut fx = open_sized(640.0, 420.0);
    fx.win.status = Status::info(text);
    fx.settle();
    let (idle, arcs) = status(&fx);
    assert!(arcs.is_empty(), "a spinner at rest: {arcs:?}");
    let (_tx, rx) = mpsc::channel();
    fx.win.job = Some(Job {
        kind: JobKind::SaveCopy { close_after: false },
        rev: fx.win.doc.rev(),
        rx,
    });
    fx.settle();
    let (busy, arcs) = status(&fx);
    assert_eq!(arcs.len(), 1, "one spinner painted before the status");
    assert!(
        busy.left() > idle.left() + 10.0,
        "nothing before the status: {idle:?} → {busy:?}"
    );
    assert!((busy.center().y - idle.center().y).abs() < 0.5);
}

/// Held from the press, not from the drag: a save result that lands after the button went down
/// but before the pointer moved far enough to count as a drag still waits for the release.
#[test]
fn a_save_result_landing_between_press_and_drag_waits_for_the_release() {
    let mut fx = open();
    fx.settle();
    let map = fx.win.map;
    let note = "not kept: XMP, comment".to_string();
    let (tx, rx) = mpsc::channel();
    fx.win.job = Some(Job {
        kind: JobKind::Save { close_after: false },
        rev: fx.win.doc.rev(),
        rx,
    });
    let a = fx.at(10.0, 10.0);
    fx.drv.move_to(&mut fx.win, a);
    fx.drv.press(&mut fx.win, PointerButton::Primary);
    assert!(!fx.win.sel.dragging(), "not a drag yet");
    tx.send(Ok(JobDone::Saved(Saved::Written {
        remote: "box:/shot.png".to_string(),
        backup: PathBuf::from("/backup/shot.png"),
        notes: Vec::new(),
        not_kept: vec![note.clone()],
    })))
    .unwrap();
    for pass in 0..5 {
        fx.drv.idle(&mut fx.win, 1);
        assert_eq!(
            fx.win.map, map,
            "the image moved under the pressed pointer ({pass})"
        );
    }
    assert!(
        fx.win.job.is_none(),
        "the result was taken while the button was down"
    );
    fx.drv.release(&mut fx.win, PointerButton::Primary);
    fx.settle();
    assert!(
        fx.drv.find_text(&note).is_some(),
        "shown whole after the release"
    );
}

/// Where an earlier copy's unsaved edits went is read whole on open, at the default width for
/// a small image (640 px), in the always-visible rows — and stays there after a save reports;
/// the status line stays free for short news.
#[test]
fn the_kept_copy_notice_is_shown_whole_on_open_and_stays() {
    let notice = "the previous copy had unsaved edits; kept them at <cache>/example-host/srv/\
                  shared/archive/photographs/2026/november/IMG_0001.png.conflict-20261116T101010Z"
        .to_string();
    let bytes = encode(&coordinates(), ImageFormat::Png, None, None)
        .unwrap()
        .bytes;
    let mut fx = open_noticed("shot.png", bytes, 640.0, 560.0, vec![notice.clone()]);
    fx.settle();
    assert!(fx.drv.find_text(&notice).is_some(), "shown whole on open");
    assert!(fx.win.status.text.is_empty(), "{}", fx.win.status.text);
    fx.select((0.0, 0.0), (120.0, 80.0));
    fx.key(Key::P, Modifiers::NONE);
    fx.key(Key::S, command(false));
    wait_for_save(&mut fx);
    fx.settle();
    assert!(
        fx.win.status.text.starts_with("saved "),
        "{}",
        fx.win.status.text
    );
    assert!(
        fx.drv.find_text(&notice).is_some(),
        "still shown after the save"
    );
}

/// Closing during a save on a narrow window: that the window closes when the save is done is
/// read whole.
#[test]
fn the_close_during_save_hint_is_shown_whole_on_a_narrow_window() {
    let mut fx = open_sized(420.0, 560.0);
    let (_tx, rx) = mpsc::channel();
    fx.win.job = Some(Job {
        kind: JobKind::Save { close_after: false },
        rev: fx.win.doc.rev(),
        rx,
    });
    use crate::gui::Window;
    assert!(!fx.win.close_requested());
    fx.settle();
    assert!(
        fx.drv.find_text(CLOSES_AFTER_SAVE).is_some(),
        "shown whole: {CLOSES_AFTER_SAVE}"
    );
}

// ---------------------------------------------------------------------------------------------
// The clipboard (spec §1 message 12): Cmd/Ctrl+C, X and V arrive as egui-winit sends them
// ([`Driver::copy`] and the rest), and what goes to the system clipboard is read off the
// commands eframe hands back to egui-winit.

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// A `w`×`h` picture, blue on its left half and red on its right, as egui-winit hands a
/// pasted image over.
fn halves(w: u32, h: u32) -> egui::ColorImage {
    let img =
        image::RgbaImage::from_fn(w, h, |x, _| image::Rgba(if x < w / 2 { BLUE } else { RED }));
    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw())
}

/// The images the passes since the last call put on the clipboard.
fn copied_images(fx: &mut Fixture) -> Vec<egui::ColorImage> {
    fx.drv
        .take_commands()
        .into_iter()
        .filter_map(|c| match c {
            egui::OutputCommand::CopyImage(image) => Some(image),
            _ => None,
        })
        .collect()
}

fn pixel(img: &egui::ColorImage, x: usize, y: usize) -> [u8; 4] {
    img.pixels[y * img.width() + x].to_srgba_unmultiplied()
}

/// Every pixel of `img` outside `rect` is as in `before`.
fn untouched_outside(img: &DynamicImage, before: &DynamicImage, [rx, ry, rw, rh]: [u32; 4]) {
    for (x, y, p) in img.pixels() {
        let inside = (rx..rx + rw).contains(&x) && (ry..ry + rh).contains(&y);
        if !inside {
            assert_eq!(
                p,
                before.get_pixel(x, y),
                "({x},{y}) is outside {rx},{ry} {rw}×{rh}"
            );
        }
    }
}

/// Cmd/Ctrl+C with a rectangle puts exactly its pixels on the clipboard as an image; the
/// picture is not touched (C alone crops — Cmd/Ctrl+C must not) and the rectangle stays.
#[test]
fn command_c_copies_the_rectangle_as_an_image() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    let before = fx.win.doc.img.clone();
    fx.drv.take_commands();
    fx.drv.copy(&mut fx.win);
    let copied = copied_images(&mut fx);
    assert_eq!(copied.len(), 1, "one image to the clipboard");
    assert_eq!(copied[0].size, [60, 50]);
    assert_eq!(pixel(&copied[0], 0, 0), [40, 30, 0, 255]);
    assert_eq!(pixel(&copied[0], 59, 49), [99, 79, 0, 255]);
    assert_eq!(fx.win.doc.img, before, "not cropped, not changed");
    assert!(!fx.win.doc.can_undo());
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]), "still selected");
    assert_eq!(fx.win.status.text, "copied 60×50");
}

#[test]
fn command_c_without_a_rectangle_copies_the_whole_image() {
    let mut fx = open();
    fx.drv.take_commands();
    fx.drv.copy(&mut fx.win);
    let copied = copied_images(&mut fx);
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].size, [W as usize, H as usize]);
    assert_eq!(pixel(&copied[0], 239, 159), [239, 159, 0, 255]);
    assert_eq!(fx.win.status.text, "copied 240×160");
}

/// Cmd/Ctrl+X: the rectangle's pixels go to the clipboard and the rectangle — only it — is left
/// in the background colour (white by default); Cmd/Ctrl+Z brings back exactly what it had.
#[test]
fn command_x_cuts_the_rectangle_to_the_clipboard_and_leaves_the_background() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.take_commands();
    fx.drv.cut(&mut fx.win);
    let copied = copied_images(&mut fx);
    assert_eq!(copied.len(), 1, "one image to the clipboard");
    assert_eq!(copied[0].size, [60, 50]);
    assert_eq!(pixel(&copied[0], 0, 0), [40, 30, 0, 255]);
    let img = &fx.win.doc.img;
    for (x, y) in [(40, 30), (99, 79), (70, 55)] {
        assert_eq!(img.get_pixel(x, y).0, WHITE, "({x},{y})");
    }
    untouched_outside(img, &before, [40, 30, 60, 50]);
    assert_eq!(img.color(), before.color(), "pixel type kept");
    assert_eq!(fx.win.status.text, "cut 60×50");
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]), "still selected");
    fx.key(Key::Z, command(false));
    assert_eq!(fx.win.doc.img, before, "undo restores the exact pixels");
}

#[test]
fn command_x_without_a_rectangle_cuts_nothing() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.drv.take_commands();
    fx.drv.cut(&mut fx.win);
    assert!(copied_images(&mut fx).is_empty());
    assert_eq!(fx.win.doc.img, before);
    assert!(!fx.win.doc.can_undo());
    assert_eq!(fx.win.status.text, "draw a rectangle first");
}

/// Cmd/Ctrl+V with an image on the clipboard stretches it over the rectangle (the default
/// choice), one undo step.
#[test]
fn command_v_stretches_a_pasted_image_over_the_rectangle_by_default() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.paste_image(&mut fx.win, halves(30, 25));
    let img = &fx.win.doc.img;
    assert_eq!(img.get_pixel(40, 30).0, BLUE);
    assert_eq!(img.get_pixel(41, 78).0, BLUE);
    assert_eq!(img.get_pixel(98, 31).0, RED);
    assert_eq!(img.get_pixel(99, 79).0, RED);
    untouched_outside(img, &before, [40, 30, 60, 50]);
    assert_eq!(img.color(), before.color(), "pixel type kept");
    assert_eq!(fx.win.status.text, "pasted image 30×25 → 60×50 (stretch)");
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]), "still selected");
    fx.key(Key::Z, command(false));
    assert_eq!(fx.win.doc.img, before, "one undo step, exact pixels back");
}

/// "Fit" (a toolbar choice): the picture keeps its aspect, centred, and the rest of the
/// rectangle gets the background colour.
#[test]
fn the_fit_choice_keeps_the_aspect_and_fills_the_rest_with_the_background() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.settle();
    fx.drv.click_text(&mut fx.win, "Fit");
    fx.select((40.0, 30.0), (100.0, 80.0));
    // 30×10 into 60×50: 60×20, rows 45..65.
    fx.drv.paste_image(&mut fx.win, halves(30, 10));
    let img = &fx.win.doc.img;
    assert_eq!(img.get_pixel(41, 31).0, WHITE, "above the picture");
    assert_eq!(img.get_pixel(41, 44).0, WHITE, "above the picture");
    assert_eq!(img.get_pixel(41, 45).0, BLUE);
    assert_eq!(img.get_pixel(98, 64).0, RED);
    assert_eq!(img.get_pixel(98, 65).0, WHITE, "below the picture");
    assert_eq!(img.get_pixel(99, 79).0, WHITE, "below the picture");
    untouched_outside(img, &before, [40, 30, 60, 50]);
    assert_eq!(fx.win.status.text, "pasted image 30×10 → 60×20 (fit)");
}

/// "1:1": unscaled at the rectangle's top-left, cut off at its edges; what it does not cover
/// keeps its pixels.
#[test]
fn the_one_to_one_choice_pastes_unscaled_at_the_top_left_clipped_to_the_rectangle() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.settle();
    fx.drv.click_text(&mut fx.win, "1:1");
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.paste_image(&mut fx.win, halves(80, 20));
    let img = &fx.win.doc.img;
    assert_eq!(img.get_pixel(40, 30).0, BLUE);
    assert_eq!(img.get_pixel(79, 49).0, BLUE);
    assert_eq!(img.get_pixel(80, 30).0, RED);
    assert_eq!(img.get_pixel(99, 49).0, RED);
    // Below the picture, inside the rectangle: as before.
    untouched_outside(img, &before, [40, 30, 60, 20]);
    assert_eq!(fx.win.status.text, "pasted image 80×20 → 60×20 (1:1)");
}

/// No rectangle: the picture goes 1:1 at the image's top-left, cut off at its edges, and the
/// pasted area becomes the selection.
#[test]
fn command_v_without_a_rectangle_pastes_at_the_top_left_and_selects_it() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.drv.paste_image(&mut fx.win, halves(300, 50));
    let img = &fx.win.doc.img;
    assert_eq!(img.get_pixel(0, 0).0, BLUE);
    assert_eq!(img.get_pixel(149, 49).0, BLUE);
    assert_eq!(img.get_pixel(150, 0).0, RED);
    assert_eq!(img.get_pixel(239, 49).0, RED);
    untouched_outside(img, &before, [0, 0, 240, 50]);
    assert_eq!(
        fx.rect(),
        Some([0, 0, 240, 50]),
        "the pasted area is selected"
    );
    assert_eq!(fx.win.status.text, "pasted image 300×50 → 240×50 (1:1)");
}

/// Text on the clipboard is drawn into the rectangle in the text colour (black by default) —
/// nothing outside it changes — and is one undo step.
#[test]
fn command_v_draws_pasted_text_inside_the_rectangle_only() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.select((40.0, 30.0), (200.0, 120.0));
    fx.drv.paste_text(&mut fx.win, "sopen 한글");
    // Exactly what the text drawing makes of it (its own tests check the glyphs).
    let mut expected = before.clone();
    let faces: Vec<&fonts::Face> = fonts::hangul()
        .into_iter()
        .chain([fonts::fallback()])
        .collect();
    let rect = [40, 30, 160, 90];
    clip::draw_text(
        &mut expected,
        rect,
        "sopen 한글",
        [0, 0, 0, 255],
        &faces,
        clip::TextSize::Fill,
    );
    assert!(
        fx.win.doc.img == expected,
        "the window drew other pixels than draw_text"
    );
    let img = &fx.win.doc.img;
    let dark = img
        .pixels()
        .filter(|(x, y, p)| p != &before.get_pixel(*x, *y) && p.0[..3].iter().all(|c| *c < 60))
        .count();
    assert!(dark > 100, "text drawn: {dark} dark pixels");
    untouched_outside(img, &before, [40, 30, 160, 90]);
    if fonts::hangul().is_some() {
        // Every letter drawn, 한 and 글 included.
        assert_eq!(fx.win.status.text, "pasted text (8 chars)");
    } else {
        assert_eq!(
            fx.win.status.text,
            "pasted text (8 chars) · no Hangul font found, so Hangul may not render"
        );
    }
    fx.key(Key::Z, command(false));
    assert_eq!(fx.win.doc.img, before, "one undo step, exact pixels back");
}

/// Korean as Finder copies a file name — decomposed into conjoining jamo (NFD) — pastes the
/// same pixels and the same status as the composed text.
#[test]
fn command_v_with_decomposed_korean_pastes_like_composed_korean() {
    let nfd = "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}";
    let paste = |text: &str| {
        let mut fx = open();
        fx.select((40.0, 30.0), (200.0, 120.0));
        fx.drv.paste_text(&mut fx.win, text);
        (fx.win.doc.img.clone(), fx.win.status.text.clone())
    };
    let (composed, said) = paste("한글");
    let (decomposed, says) = paste(nfd);
    assert_eq!(says, said);
    assert!(
        decomposed == composed,
        "NFD 한글 drew other pixels than NFC 한글"
    );
}

/// Text copied on Windows (`\r\n` line breaks) pastes the same pixels and the same status as
/// the same text with `\n`.
#[test]
fn command_v_with_windows_line_breaks_pastes_like_newlines() {
    let paste = |text: &str| {
        let mut fx = open();
        fx.select((40.0, 30.0), (200.0, 120.0));
        fx.drv.paste_text(&mut fx.win, text);
        (fx.win.doc.img.clone(), fx.win.status.text.clone())
    };
    let (lf, said) = paste("one two three\nfour\n\nfive");
    let (crlf, says) = paste("one two three\r\nfour\r\n\r\nfive");
    assert_eq!(says, said);
    assert_eq!(said, "pasted text (24 chars)");
    assert!(crlf == lf, "CRLF drew other pixels than LF");
}

/// Text without a rectangle: at the top-left in letters a tenth of the image's height, and
/// the block it takes becomes the selection.
#[test]
fn command_v_with_text_and_no_rectangle_writes_at_the_top_left_and_selects_it() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.drv.paste_text(&mut fx.win, "hello");
    let rect = fx.rect().expect("the text's block is selected");
    let [x, y, w, h] = rect;
    assert_eq!([x, y], [0, 0]);
    assert!((16..=24).contains(&h), "a line of 16 px letters: {rect:?}");
    assert!(w > 20 && w < W / 2, "{rect:?}");
    assert_ne!(fx.win.doc.img, before);
    untouched_outside(&fx.win.doc.img, &before, rect);
    assert_eq!(fx.win.status.text, "pasted text (5 chars)");
}

/// An image with alpha offers a transparent background: a cut then leaves the rectangle
/// transparent. An image without alpha does not offer it.
#[test]
fn a_transparent_background_is_offered_for_images_with_alpha() {
    let rgb = open();
    assert!(rgb.drv.find_text("transparent").is_none(), "not for RGB");

    let rgba = DynamicImage::ImageRgba8(ImageBuffer::from_fn(W, H, |x, y| {
        image::Rgba([x as u8, y as u8, 0, 255])
    }));
    let bytes = encode(&rgba, ImageFormat::Png, None, None).unwrap().bytes;
    let mut fx = open_bytes("alpha.png", bytes, 1000.0, 700.0);
    fx.settle();
    fx.drv.click_text(&mut fx.win, "transparent");
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.cut(&mut fx.win);
    let img = &fx.win.doc.img;
    assert_eq!(img.get_pixel(40, 30).0[3], 0, "transparent");
    assert_eq!(img.get_pixel(99, 79).0[3], 0, "transparent");
    untouched_outside(img, &rgba, [40, 30, 60, 50]);
    assert_eq!(img.color(), image::ColorType::Rgba8);
}

/// A read-only image (an animated GIF) can be copied, not cut or pasted into.
#[test]
fn a_read_only_image_copies_but_refuses_cut_and_paste() {
    let mut anim = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut anim);
        for shade in [10u8, 200] {
            let frame = image::RgbaImage::from_pixel(6, 6, image::Rgba([shade, 0, 0, 255]));
            enc.encode_frame(image::Frame::new(frame)).unwrap();
        }
    }
    let mut fx = open_bytes("a.gif", anim, 1000.0, 700.0);
    let before = fx.win.doc.img.clone();
    fx.drv.take_commands();
    fx.drv.copy(&mut fx.win);
    let copied = copied_images(&mut fx);
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].size, [6, 6]);
    fx.drv.paste_image(&mut fx.win, halves(4, 4));
    assert!(
        fx.win.status.text.starts_with("read-only — animated GIF"),
        "{}",
        fx.win.status.text
    );
    fx.drv.paste_text(&mut fx.win, "x");
    assert!(
        fx.win.status.text.starts_with("read-only"),
        "{}",
        fx.win.status.text
    );
    // No rectangle can be drawn on a read-only image; Cmd/Ctrl+X is refused for being one.
    fx.drv.take_commands();
    fx.drv.cut(&mut fx.win);
    assert!(
        copied_images(&mut fx).is_empty(),
        "nothing cut to the clipboard"
    );
    assert!(
        fx.win.status.text.starts_with("read-only — animated GIF"),
        "{}",
        fx.win.status.text
    );
    assert_eq!(fx.win.doc.img, before);
    assert!(!fx.win.doc.can_undo());
}

/// While the unsaved-changes prompt is up, the clipboard shortcuts do nothing.
#[test]
fn clipboard_shortcuts_wait_while_the_close_prompt_is_up() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.key(Key::P, Modifiers::NONE);
    use crate::gui::Window;
    assert!(!fx.win.close_requested(), "unsaved: asks");
    let before = fx.win.doc.img.clone();
    fx.drv.take_commands();
    fx.drv.copy(&mut fx.win);
    fx.drv.cut(&mut fx.win);
    fx.drv.paste_image(&mut fx.win, halves(4, 4));
    assert!(copied_images(&mut fx).is_empty());
    assert_eq!(fx.win.doc.img, before);
}

/// While the block size is being typed, Cmd/Ctrl+C, X and V belong to that text field.
#[test]
fn clipboard_shortcuts_leave_a_text_field_being_edited_alone() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    // A click on the slider's number turns it into a text field with the keyboard.
    fx.drv.click_text(&mut fx.win, "16");
    assert!(fx.drv.ctx.text_edit_focused(), "editing the block size");
    let before = fx.win.doc.img.clone();
    fx.drv.take_commands();
    fx.drv.copy(&mut fx.win);
    fx.drv.cut(&mut fx.win);
    fx.drv.paste_image(&mut fx.win, halves(4, 4));
    assert!(copied_images(&mut fx).is_empty());
    assert_eq!(fx.win.doc.img, before);
    assert!(fx.win.status.text.is_empty(), "{}", fx.win.status.text);
}

/// A Cmd/Ctrl+X held until the key repeats cuts once: the clipboard gets the picture, not the
/// blank the first cut left, and one undo brings it all back.
#[test]
fn a_held_command_x_cuts_once() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.take_commands();
    fx.drv
        .shortcut(&mut fx.win, Key::X, Some(egui::Event::Cut), 3);
    let copied = copied_images(&mut fx);
    assert_eq!(copied.len(), 1, "one image to the clipboard");
    assert_eq!(
        pixel(&copied[0], 0, 0),
        [40, 30, 0, 255],
        "the picture, not the blank"
    );
    assert_eq!(fx.win.doc.img.get_pixel(40, 30).0, WHITE);
    assert!(fx.win.doc.undo());
    assert_eq!(fx.win.doc.img, before);
    assert!(!fx.win.doc.can_undo(), "one undo step");
}

/// A held Cmd/Ctrl+V pastes once — text into the rectangle, and a picture with no rectangle
/// (whose pasted area becomes the selection the repeats would otherwise paste into).
#[test]
fn a_held_command_v_pastes_once() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.select((40.0, 30.0), (200.0, 120.0));
    let text = egui::Event::Paste("sopen".to_string());
    fx.drv.shortcut(&mut fx.win, Key::V, Some(text), 3);
    assert!(fx.win.doc.undo());
    assert!(!fx.win.doc.can_undo(), "text: one undo step");
    assert_eq!(fx.win.doc.img, before);

    let mut fx = open();
    let before = fx.win.doc.img.clone();
    let picture = egui::Event::PasteImage(std::sync::Arc::new(halves(30, 20)));
    fx.drv.shortcut(&mut fx.win, Key::V, Some(picture), 3);
    assert_eq!(fx.rect(), Some([0, 0, 30, 20]));
    assert!(fx.win.doc.undo());
    assert!(!fx.win.doc.can_undo(), "picture: one undo step");
    assert_eq!(fx.win.doc.img, before);
}

/// Pasting the same thing again after changing a choice is a new paste, not a repeat.
#[test]
fn the_same_paste_after_another_fit_is_pasted_again() {
    let mut fx = open();
    fx.settle();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.paste_image(&mut fx.win, halves(30, 10));
    assert_eq!(fx.win.doc.img.get_pixel(41, 31).0, BLUE, "stretched");
    fx.drv.click_text(&mut fx.win, "Fit");
    fx.drv.paste_image(&mut fx.win, halves(30, 10));
    assert_eq!(
        fx.win.doc.img.get_pixel(41, 31).0,
        WHITE,
        "fitted: above it"
    );
    assert_eq!(fx.win.status.text, "pasted image 30×10 → 60×20 (fit)");
    assert!(fx.win.doc.undo() && fx.win.doc.undo() && !fx.win.doc.can_undo());
}

/// The paste choices and colours sit on their own row, which fits on one line from the
/// smallest window width up (with the transparent choice an image with alpha adds).
#[test]
fn the_paste_row_is_one_line_at_every_window_width() {
    let rgba = DynamicImage::ImageRgba8(ImageBuffer::from_fn(W, H, |x, y| {
        image::Rgba([x as u8, y as u8, 0, 255])
    }));
    let bytes = encode(&rgba, ImageFormat::Png, None, None).unwrap().bytes;
    for w in [480.0, 640.0, 1400.0] {
        let mut fx = open_bytes("alpha.png", bytes.clone(), w, 400.0);
        fx.settle();
        let y = |label: &str| {
            fx.drv
                .find_text(label)
                .unwrap_or_else(|| panic!("no {label:?} at {w} px"))
                .center()
                .y
        };
        let row = y("Stretch");
        assert!((y("transparent") - row).abs() < 0.5, "{w} px");
        assert!((y("Text") - row).abs() < 0.5, "{w} px");
        // Both swatches whole on screen, on the row: white (background), black (text).
        for colour in [Color32::WHITE, Color32::BLACK] {
            let swatch = fx
                .drv
                .rects()
                .into_iter()
                .any(|(r, fill, _)| fill == colour && (r.center().y - row).abs() < 3.0);
            assert!(swatch, "{colour:?} swatch shown whole at {w} px");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// A held shortcut against a new press: egui-winit sends a repeat the same way as a press.

/// Cmd/Ctrl held throughout, X pressed, let go, pressed again: two cuts.
#[test]
fn command_x_pressed_again_after_letting_go_cuts_again() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.take_commands();
    for _ in 0..2 {
        fx.drv
            .frame(&mut fx.win, vec![egui::Event::Cut], command(false));
        fx.drv
            .frame(&mut fx.win, vec![key_up(Key::X)], command(false));
    }
    assert_eq!(copied_images(&mut fx).len(), 2, "cut twice");
    assert!(fx.win.doc.undo() && fx.win.doc.undo(), "two undo steps");
    assert!(!fx.win.doc.can_undo());
    assert_eq!(fx.win.doc.img, before);
}

/// A second Cmd/Ctrl+V after the key was let go pastes again — the same clipboard, rectangle
/// and choices: text drawn twice, a half-transparent picture laid twice.
#[test]
fn command_v_pressed_again_after_letting_go_pastes_again() {
    let translucent = {
        let img = image::RgbaImage::from_pixel(10, 10, image::Rgba([255, 0, 0, 128]));
        egui::ColorImage::from_rgba_unmultiplied([10, 10], img.as_raw())
    };
    let events = [
        egui::Event::Paste("sopen".to_string()),
        egui::Event::PasteImage(std::sync::Arc::new(translucent)),
    ];
    for event in events {
        let mut fx = open();
        let before = fx.win.doc.img.clone();
        fx.select((40.0, 30.0), (100.0, 80.0));
        fx.drv
            .frame(&mut fx.win, vec![event.clone()], command(false));
        fx.drv
            .frame(&mut fx.win, vec![key_up(Key::V)], command(false));
        let once = fx.win.doc.img.clone();
        fx.drv
            .frame(&mut fx.win, vec![event.clone()], command(false));
        fx.drv
            .frame(&mut fx.win, vec![key_up(Key::V)], command(false));
        assert_ne!(fx.win.doc.img, once, "laid again over the first");
        assert!(fx.win.doc.undo() && fx.win.doc.undo(), "two undo steps");
        assert!(!fx.win.doc.can_undo());
        assert_eq!(fx.win.doc.img, before);
    }
}

/// A paste, the rectangle moved away and back, a paste again: two pastes.
#[test]
fn a_paste_after_moving_the_rectangle_away_and_back_pastes_again() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.paste_text(&mut fx.win, "sopen");
    let (inside, away) = (fx.at(70.0, 55.0), fx.at(90.0, 65.0));
    fx.drv
        .drag(&mut fx.win, PointerButton::Primary, inside, away);
    assert_eq!(fx.rect(), Some([60, 40, 60, 50]), "moved away");
    fx.drv
        .drag(&mut fx.win, PointerButton::Primary, away, inside);
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]), "and back");
    fx.drv.paste_text(&mut fx.win, "sopen");
    assert!(fx.win.doc.undo() && fx.win.doc.undo(), "two undo steps");
    assert!(!fx.win.doc.can_undo());
}

/// The window losing focus, or Cmd/Ctrl going up, ends a held Cmd/Ctrl+V (its release may
/// never reach the window): the next press pastes.
#[test]
fn losing_focus_or_letting_go_of_command_ends_a_held_shortcut() {
    let paste = egui::Event::Paste("sopen".to_string());
    let gaps: [Vec<(Vec<egui::Event>, Modifiers)>; 2] = [
        vec![
            (vec![egui::Event::WindowFocused(false)], command(false)),
            (vec![egui::Event::WindowFocused(true)], command(false)),
        ],
        vec![(Vec::new(), Modifiers::NONE)],
    ];
    for (case, gap) in ["focus lost", "command let go"].into_iter().zip(gaps) {
        let mut fx = open();
        fx.select((40.0, 30.0), (100.0, 80.0));
        fx.drv
            .frame(&mut fx.win, vec![paste.clone()], command(false));
        for (events, mods) in gap {
            fx.drv.frame(&mut fx.win, events, mods);
        }
        fx.drv
            .frame(&mut fx.win, vec![paste.clone()], command(false));
        assert!(
            fx.win.doc.undo() && fx.win.doc.undo(),
            "{case}: two undo steps"
        );
        assert!(!fx.win.doc.can_undo(), "{case}");
    }
}

/// Drawing a rectangle is only that: no pixel, no undo step, nothing to the clipboard.
#[test]
fn drawing_a_rectangle_changes_and_copies_nothing() {
    let mut fx = open();
    let before = fx.win.doc.img.clone();
    fx.drv.take_commands();
    fx.select((40.0, 30.0), (100.0, 80.0));
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]));
    assert_eq!(fx.win.doc.img, before);
    assert!(!fx.win.doc.can_undo());
    assert!(fx.drv.take_commands().is_empty(), "no clipboard command");
}

/// The background swatch, changed through its own picker (its "G 255" value dragged down to
/// 0), is what Cmd/Ctrl+X leaves.
#[test]
fn a_background_picked_on_the_swatch_is_what_a_cut_leaves() {
    let mut fx = open();
    fx.settle();
    fx.select((40.0, 30.0), (100.0, 80.0));
    let row = fx
        .drv
        .find_text("Background")
        .expect("the label")
        .center()
        .y;
    let swatch = fx
        .drv
        .rects()
        .into_iter()
        .find(|(r, fill, _)| *fill == Color32::WHITE && (r.center().y - row).abs() < 3.0)
        .expect("the white background swatch")
        .0;
    fx.drv.click(&mut fx.win, swatch.center());
    let g = fx
        .drv
        .find_text("G ")
        .expect("the picker's green value")
        .center();
    fx.drv.drag(
        &mut fx.win,
        PointerButton::Primary,
        g,
        g - Vec2::new(600.0, 0.0),
    );
    // The picker stays open (Esc would clear the rectangle too); the cut goes to the image.
    fx.drv.cut(&mut fx.win);
    assert_eq!(fx.win.status.text, "cut 60×50");
    assert_eq!(fx.win.doc.img.get_pixel(40, 30).0, [255, 0, 255, 255]);
    assert_eq!(fx.win.doc.img.get_pixel(99, 79).0, [255, 0, 255, 255]);
}

/// A Cmd/Ctrl+V let go while the shortcuts are off (here: the close prompt is up) still ends
/// the held paste: after Cancel — Cmd/Ctrl held all along — the next press pastes.
#[test]
fn a_key_let_go_while_the_close_prompt_is_up_still_ends_a_held_paste() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    let cmd = command(false);
    let paste = egui::Event::Paste("sopen".to_string());
    fx.drv.frame(&mut fx.win, vec![paste.clone()], cmd);
    use crate::gui::Window;
    assert!(!fx.win.close_requested(), "unsaved: asks");
    fx.drv.frame(&mut fx.win, vec![key_up(Key::V)], cmd);
    for _ in 0..3 {
        fx.drv.frame(&mut fx.win, Vec::new(), cmd); // the prompt lays itself out
    }
    let cancel = fx.drv.find_text("Cancel").expect("the prompt").center();
    for event in [
        egui::Event::PointerMoved(cancel),
        egui::Event::PointerButton {
            pos: cancel,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: cmd,
        },
        egui::Event::PointerButton {
            pos: cancel,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: cmd,
        },
    ] {
        fx.drv.frame(&mut fx.win, vec![event], cmd);
    }
    assert!(!fx.win.prompt, "cancelled");
    fx.drv.frame(&mut fx.win, vec![paste], cmd);
    assert!(fx.win.doc.undo() && fx.win.doc.undo(), "two undo steps");
    assert!(!fx.win.doc.can_undo());
}

/// On its own the window has PC Shell's F-key row, with F3 Exit, and F3 goes through the real
/// close: with an edit the shell's close is refused and the unsaved-changes prompt comes up;
/// Discard closes. Without an edit it closes at once.
#[test]
fn f3_closes_the_window_through_its_prompt() {
    let mut fx = open();
    fx.drv.as_shell();
    fx.settle();
    assert!(fx.drv.find_text("Exit   ").is_some(), "the F-key row");
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.key(Key::P, Modifiers::NONE);
    assert!(fx.win.doc.unsaved(), "an edit");
    fx.key(Key::F3, Modifiers::NONE);
    assert_eq!(fx.drv.refused_closes, 1, "the close is refused");
    assert!(!fx.drv.window_closed);
    assert!(fx.drv.find_text("Unsaved changes").is_some(), "the prompt");
    fx.drv.click_text(&mut fx.win, "Discard");
    fx.drv.idle(&mut fx.win, 1);
    assert!(fx.drv.window_closed, "Discard closes it");
    let mut clean = open();
    clean.drv.as_shell();
    clean.settle();
    clean.key(Key::F3, Modifiers::NONE);
    assert_eq!(
        (clean.drv.refused_closes, clean.drv.window_closed),
        (0, true)
    );
}

/// F5 is PC Shell's Save, as Cmd/Ctrl+S: it saves an edit — and nothing while a text field
/// (the block size) has the typing, while the unsaved-changes prompt is up, or while the
/// picture is read-only. The F-key row lists it, and so does the browser's when it hosts the
/// window.
#[test]
fn f5_saves_as_command_s_does_and_only_where_it_would() {
    let mut fx = open();
    fx.settle();
    assert!(fx.drv.find_text("Save   ").is_some(), "5Save in the row");
    assert_eq!(
        crate::gui::Window::keys(&fx.win),
        crate::gui::chrome::IMAGE_KEYS
    );
    let original = std::fs::read(&fx.path).unwrap();
    fx.select((0.0, 0.0), (120.0, 80.0));
    fx.key(Key::C, Modifiers::NONE);
    // The block size field has the typing: F5 is not for it either.
    fx.drv.click_text(&mut fx.win, "16");
    assert!(fx.drv.ctx.text_edit_focused());
    fx.key(Key::F5, Modifiers::NONE);
    assert!(!fx.win.saving_or_queued(), "F5 in a field saves nothing");
    assert_eq!(std::fs::read(&fx.path).unwrap(), original);
    fx.drv.ctx.memory_mut(|m| m.stop_text_input());
    fx.drv
        .ctx
        .memory_mut(|m| m.focused().map(|id| m.surrender_focus(id)));
    fx.drv.idle(&mut fx.win, 2);
    assert!(!fx.drv.ctx.egui_wants_keyboard_input());
    // Under the prompt.
    assert!(!crate::gui::Window::close_requested(&mut fx.win));
    fx.drv.idle(&mut fx.win, 2);
    fx.key(Key::F5, Modifiers::NONE);
    assert!(
        !fx.win.saving_or_queued(),
        "F5 under the prompt saves nothing"
    );
    fx.drv.click_text(&mut fx.win, "Cancel");
    // F5 saves.
    fx.key(Key::F5, Modifiers::NONE);
    wait_for_save(&mut fx);
    assert!(
        fx.win.status.text.starts_with("saved "),
        "{}",
        fx.win.status.text
    );
    let saved = image::load_from_memory(&std::fs::read(&fx.path).unwrap()).unwrap();
    assert_eq!((saved.width(), saved.height()), (120, 80));
    // Read-only: nothing.
    fx.select((10.0, 10.0), (60.0, 40.0));
    fx.key(Key::C, Modifiers::NONE);
    let written = std::fs::read(&fx.path).unwrap();
    fx.win.doc.read_only = Some("a test".into());
    fx.key(Key::F5, Modifiers::NONE);
    assert!(!fx.win.saving_or_queued(), "F5 read-only saves nothing");
    assert_eq!(std::fs::read(&fx.path).unwrap(), written);
}

/// 04 §3: F5 saves with no modifier only; Shift+F5 and Alt+F5 start nothing.
#[test]
fn f5_saves_only_without_modifiers() {
    let mut fx = open();
    fx.select((10.0, 10.0), (60.0, 40.0));
    fx.key(Key::C, Modifiers::NONE);
    assert!(fx.win.doc.dirty());
    for mods in [Modifiers::SHIFT, Modifiers::ALT] {
        fx.key(Key::F5, mods);
        assert!(!fx.win.saving_or_queued(), "{mods:?}+F5 started a save");
    }
    fx.key(Key::F5, Modifiers::NONE);
    assert!(
        fx.win.saving_or_queued() || fx.win.status.text.starts_with("saved"),
        "F5 alone saves: {}",
        fx.win.status.text
    );
    fx.drv.until(&mut fx.win, 20, |w| !w.saving_or_queued());
}

/// The picture's place for the view's keys: the scale is the map's (screen points per image
/// pixel, at 1 pixel per point in the test kit).
fn scale(fx: &Fixture) -> f32 {
    fx.win.map.expect("drawn").scale()
}

/// 08 §4a: `F` is full screen — the platform asked (the test kit records it as egui's
/// `Fullscreen`), the toolbar, the paste row and the F-key row hidden, the one status row kept,
/// no frame around the picture — and Esc leaves it before any other Esc meaning: the rectangle
/// stays, then a second Esc clears it. `F` again leaves it too. (Mutation: the full-screen Esc
/// below the rectangle's clears the rectangle first — this test fails.)
#[test]
fn f_is_full_screen_and_esc_leaves_it_first() {
    let mut fx = open();
    assert!(fx.drv.find_text("Crop  C").is_some(), "the toolbar, before");
    assert!(fx.drv.find_text("Exit").is_some(), "the F-key row, before");
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.drv.take_viewport_commands();
    fx.key(Key::F, Modifiers::NONE);
    fx.settle();
    assert_eq!(fx.drv.full_screen, Some(crate::gui::Display::Current));
    assert!(fx
        .drv
        .take_viewport_commands()
        .contains(&egui::ViewportCommand::Fullscreen(true)));
    assert!(fx.drv.find_text("Crop  C").is_none(), "no toolbar");
    assert!(fx.drv.find_text("Paste").is_none(), "no paste row");
    assert!(fx.drv.find_text("Exit").is_none(), "no F-key row");
    let status = fx
        .drv
        .text_starting_with("240×160")
        .expect("the status row");
    assert!(status.contains('%'), "{status}");
    // The picture's room is the window's but its status row: wider than the frame's inside.
    let room = fx.win.room.unwrap();
    assert!(room.x >= 1000.0 - 0.5, "{room:?}");
    // Esc: full screen first.
    fx.key(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, None, "Esc left full screen");
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]), "the rectangle stays");
    assert!(fx
        .drv
        .take_viewport_commands()
        .contains(&egui::ViewportCommand::Fullscreen(false)));
    fx.key(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.rect(), None, "a second Esc clears the rectangle");
    // F, then F again.
    fx.key(Key::F, Modifiers::NONE);
    assert!(fx.drv.full_screen.is_some());
    fx.key(Key::F, Modifiers::NONE);
    assert!(fx.drv.full_screen.is_none());
    // Shift+F is another key (the player's span, ssot item 12).
    fx.key(Key::F, Modifiers::SHIFT);
    assert!(fx.drv.full_screen.is_none());
}

/// 08 §4a: contain by default (the whole picture, aspect kept, as large as the room allows —
/// the smaller of the two ratios); `0` flips to fill (the larger: no black, the longer side cut)
/// and back. A 4:3 picture full screen on a 16:9 window. (Mutation: fill as the smaller ratio —
/// this test fails.)
#[test]
fn zero_flips_contain_and_fill() {
    let img = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(400, 300, Rgb([9, 9, 9])));
    let bytes = encode(&img, ImageFormat::Png, None, None).unwrap().bytes;
    let mut fx = open_bytes("four-three.png", bytes, 1600.0, 900.0);
    fx.key(Key::F, Modifiers::NONE);
    fx.settle();
    let room = fx.win.room.unwrap();
    let (x, y) = (room.x / 400.0, room.y / 300.0);
    assert!(x > y, "the room is wider than the picture: {room:?}");
    assert!(
        (scale(&fx) - x.min(y)).abs() < 1e-3,
        "contain: {}",
        scale(&fx)
    );
    let status = fx.drv.text_starting_with("400×300").unwrap();
    assert!(status.contains("contain"), "{status}");
    fx.key(Key::Num0, Modifiers::NONE);
    assert!((scale(&fx) - x.max(y)).abs() < 1e-3, "fill: {}", scale(&fx));
    let disp = fx.win.map.unwrap().disp;
    let panel = Rect::from_center_size(disp.center(), room);
    assert!(
        disp.left() <= panel.left() + 0.5 && disp.right() >= panel.right() - 0.5,
        "no black at the sides: {disp:?} in {panel:?}"
    );
    assert!(disp.height() > room.y, "the top and bottom are cut");
    fx.settle();
    assert!(fx
        .drv
        .text_starting_with("400×300")
        .unwrap()
        .contains("fill"));
    fx.key(Key::Num0, Modifiers::NONE);
    assert!((scale(&fx) - x.min(y)).abs() < 1e-3, "contain again");
}

/// 08 §4a: `A` (and `1`, in a window of its own) is 100 %; `+` / `-` (and Cmd/Ctrl `=` / `-`)
/// step the zoom about the centre, which stays where it is.
#[test]
fn a_is_100_percent_and_plus_and_minus_step() {
    let mut fx = open();
    let fit = scale(&fx);
    fx.key(Key::A, Modifiers::NONE);
    assert!((scale(&fx) - 1.0).abs() < 1e-4, "A: {}", scale(&fx));
    fx.key(Key::Num0, Modifiers::NONE);
    fx.key(Key::Num0, Modifiers::NONE);
    assert!((scale(&fx) - fit).abs() < 1e-4, "0 twice: the fit again");
    fx.key(Key::Num1, Modifiers::NONE);
    assert!((scale(&fx) - 1.0).abs() < 1e-4, "1: {}", scale(&fx));
    let centre = fx.win.map.unwrap().disp.center();
    fx.key(Key::Plus, Modifiers::SHIFT);
    assert!((scale(&fx) - crate::gui::zoom::STEP).abs() < 1e-4, "+");
    assert!((fx.win.map.unwrap().disp.center() - centre).length() < 0.01);
    fx.key(Key::Equals, command(false));
    assert!(
        (scale(&fx) - crate::gui::zoom::STEP.powi(2)).abs() < 1e-4,
        "Cmd+="
    );
    fx.key(Key::Minus, Modifiers::NONE);
    fx.key(Key::Minus, command(false));
    assert!(
        (scale(&fx) - 1.0).abs() < 1e-4,
        "- and Cmd+-: {}",
        scale(&fx)
    );
    // Alt with them is another key, and so is Shift with `-` (08 §4a; `+` takes the Shift its
    // layout needs).
    fx.key(Key::Plus, Modifiers::ALT);
    fx.key(Key::Minus, Modifiers::ALT);
    fx.key(Key::Minus, Modifiers::SHIFT);
    assert!(
        (scale(&fx) - 1.0).abs() < 1e-4,
        "Alt, Shift: {}",
        scale(&fx)
    );
    fx.settle();
    let status = fx.drv.text_starting_with("240×160").unwrap();
    assert!(
        status.contains("100%") && !status.contains("contain"),
        "{status}"
    );
}

/// 08 §4a: in full screen a plain drag moves the picture — there is no rectangle — and the
/// rectangle drawn before stays as it was; out of full screen the drag draws the rectangle again,
/// on the right pixels under the zoom. ← / → ask for the folder's previous / next image (a
/// window of its own and the browser carry them out); Shift with them is another key.
#[test]
fn full_screen_drag_pans_and_arrows_ask_for_a_step() {
    let mut fx = open();
    fx.select((40.0, 30.0), (100.0, 80.0));
    fx.key(Key::F, Modifiers::NONE);
    fx.key(Key::Num0, Modifiers::NONE);
    fx.key(Key::Plus, Modifiers::NONE);
    fx.settle();
    let before = fx.at(120.0, 80.0);
    fx.drv.drag(
        &mut fx.win,
        PointerButton::Primary,
        before,
        before + Vec2::new(-120.0, -60.0),
    );
    let after = fx.at(120.0, 80.0);
    assert!(
        (after - before - Vec2::new(-120.0, -60.0)).length() < 2.0,
        "{before:?} → {after:?}"
    );
    assert_eq!(fx.rect(), Some([40, 30, 60, 50]), "the rectangle untouched");
    fx.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(crate::gui::Window::take_step(&mut fx.win), Some(1));
    fx.key(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(crate::gui::Window::take_step(&mut fx.win), Some(-1));
    assert_eq!(
        crate::gui::Window::take_step(&mut fx.win),
        None,
        "taken once"
    );
    fx.key(Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(crate::gui::Window::take_step(&mut fx.win), None);
    let kept = crate::gui::Window::kept(&fx.win);
    assert_eq!(
        kept,
        crate::gui::Kept {
            full: true,
            fill: true,
            played: None,
        }
    );
    // Out of full screen: a drag is the rectangle again.
    fx.key(Key::Escape, Modifiers::NONE);
    fx.key(Key::Num0, Modifiers::NONE);
    fx.select((130.0, 90.0), (150.0, 104.0));
    assert_eq!(fx.rect(), Some([130, 90, 20, 14]));
}

/// 08 §4a, 10 §8: in the terminal `F` makes the picture fill the terminal — its region all of
/// the grid but the one status row, no frame, no toolbar row, no F-key row — and `F` again
/// gives the frame back.
#[test]
fn f_in_a_terminal_makes_the_picture_fill_the_grid_but_its_status_row() {
    use crate::gui::cells;
    // 100 × 30 cells of 8 × 16 points.
    let mut fx = open_sized(800.0, 480.0);
    crate::gui::mark_terminal(&fx.drv.ctx);
    fx.drv.idle(&mut fx.win, 3);
    let region = |fx: &Fixture| {
        let regions = cells::regions(&fx.drv.ctx);
        let r = regions
            .iter()
            .find(|r| r.picture.is_some())
            .expect("the picture's region");
        (r.origin, r.cells)
    };
    let (_, framed) = region(&fx);
    assert!(
        framed.width < 100 && framed.height < 29,
        "inside its frame: {framed:?}"
    );
    fx.key(Key::F, Modifiers::NONE);
    fx.drv.idle(&mut fx.win, 2);
    let (origin, full) = region(&fx);
    assert_eq!(origin, Pos2::ZERO, "from the grid's first cell");
    assert_eq!(
        (full.x, full.y, full.width, full.height),
        (0, 0, 100, 29),
        "all of the grid but the status row"
    );
    assert!(
        fx.drv.text_starting_with("240×160").is_some(),
        "the status row"
    );
    fx.key(Key::F, Modifiers::NONE);
    fx.drv.idle(&mut fx.win, 2);
    assert_eq!(region(&fx).1, framed, "the frame again");
}

/// 08 §4a: F1's page in a window of its own lists the view's keys — full screen, contain ↔
/// fill, 100 % with A and 1, the zoom — and the folder's arrows.
#[test]
fn f1_lists_the_view_keys() {
    let mut fx = open();
    fx.key(Key::F1, Modifiers::NONE);
    fx.drv.idle(&mut fx.win, 2);
    let texts: Vec<String> = fx.drv.texts().into_iter().map(|(_, _, t)| t).collect();
    let all = texts.join("\n");
    for said in [
        "Full screen",
        "Contain ↔ fill",
        "A · 1",
        "folder's previous",
    ] {
        assert!(all.contains(said), "{said:?} in:\n{all}");
    }
}

/// 08 §4a: a toggle held down flips once — its auto-repeat (egui marks a press of a key already
/// down `repeat`, `input_state/mod.rs:411` in egui 0.37) is not another press: `F` held stays full
/// screen, `0` held stays fill; `+` held keeps stepping.
#[test]
fn a_held_toggle_flips_once() {
    let mut fx = open();
    let down = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    // Two presses with no release between: the second is the key's auto-repeat.
    for key in [Key::F, Key::Num0] {
        for _ in 0..2 {
            fx.drv.frame(&mut fx.win, vec![down(key)], Modifiers::NONE);
        }
        fx.drv
            .frame(&mut fx.win, vec![key_up(key)], Modifiers::NONE);
    }
    assert!(fx.drv.full_screen.is_some(), "F held: full screen, once");
    assert!(fx.win.view.fill, "0 held: fill, once");
    let before = scale(&fx);
    for _ in 0..3 {
        fx.drv
            .frame(&mut fx.win, vec![down(Key::Plus)], Modifiers::NONE);
    }
    fx.drv
        .frame(&mut fx.win, vec![key_up(Key::Plus)], Modifiers::NONE);
    fx.drv.idle(&mut fx.win, 1);
    let want = before * crate::gui::zoom::STEP.powi(3);
    assert!(
        (scale(&fx) - want).abs() < 1e-3,
        "+ held steps: {}",
        scale(&fx)
    );
}

/// 08 §4a: Cmd/Ctrl+W on a window of its own full screen leaves full screen as the window closes
/// (the closing pass applies none, `gui::full_screen_after`), as the shell runs it.
#[test]
fn closing_a_full_screen_window_leaves_full_screen() {
    let mut fx = open();
    fx.drv.as_shell();
    fx.key(Key::F, Modifiers::NONE);
    assert!(fx.drv.full_screen.is_some());
    fx.drv.take_viewport_commands();
    // The press asks to close; the next pass carries the close, and is the window's last.
    let w = |pressed| egui::Event::Key {
        key: Key::W,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: command(false),
    };
    fx.drv.frame(&mut fx.win, vec![w(true)], command(false));
    assert!(!fx.drv.window_closed);
    fx.drv.frame(&mut fx.win, vec![w(false)], Modifiers::NONE);
    assert!(fx.drv.window_closed, "Cmd+W closed it");
    assert_eq!(fx.drv.full_screen, None, "left in the closing pass");
    assert!(fx
        .drv
        .take_viewport_commands()
        .contains(&egui::ViewportCommand::Fullscreen(false)));
}

/// 08 §4a: what the host tells an image that does not decode (why ← / → went nowhere) is on its
/// own status row, after the reason — full screen keeps that row.
#[test]
fn a_broken_image_shows_what_it_is_told() {
    let mut win = Broken::new("host:/b.png".into(), "not a picture".into());
    let mut drv = Driver::new(800.0, 500.0);
    crate::gui::Window::keep(
        &mut win,
        crate::gui::Kept {
            full: true,
            fill: false,
            played: None,
        },
    );
    crate::gui::Window::tell(&mut win, Status::info("no other image in this folder"));
    drv.idle(&mut win, 2);
    let row = drv.text_starting_with("host:/b.png").unwrap_or_default();
    assert!(
        row.contains("not a picture") && row.contains("no other image"),
        "{row}"
    );
}

/// 17 §4 (PL-display, A1): `N` moves the window to the next display — centred on it, its size kept
/// where it fits — and names it on the status row for 3 s; around the ends; `Shift+N` the
/// previous one. Full screen is not asked.
#[test]
fn pl_display_n_moves_the_window_to_the_next_display_around_the_ends() {
    use crate::gui::display::{tests::three, Placed, Plan};
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::N, Modifiers::NONE);
    // Middle (2/3) → Right (3/3): 2560×1440 points from 2560, the 1000×700 window in the middle.
    let placed = Placed {
        at: (2560.0 + 780.0, 370.0),
        inner: None,
    };
    assert_eq!(fx.drv.moves, [Plan::Window { to: 2, placed }]);
    let right = "display 3/3 — Right 3840×2160 ×1.5";
    assert_eq!(fx.win.status.text, right);
    assert!(fx.drv.find_text(right).is_some(), "on the status row");
    // Around the end: Right → Left; Shift+N back to Right.
    fx.key(Key::N, Modifiers::NONE);
    assert_eq!(fx.win.status.text, "display 1/3 — Left 1920×1080 ×1");
    fx.key(Key::N, Modifiers::SHIFT);
    assert_eq!(fx.win.status.text, right);
    let to: Vec<_> = (fx.drv.moves.iter())
        .map(|p| match p {
            Plan::Window { to, .. } => *to,
            Plan::FullScreen { .. } => panic!("full screen: {p:?}"),
        })
        .collect();
    assert_eq!(to, [2, 0, 2]);
    assert_eq!(fx.drv.full_screen, None, "no full screen asked");
    // Said for 3 s by egui's clock (the kit's passes are 1/60 s apart), then gone.
    fx.drv.idle(&mut fx.win, 170);
    assert_eq!(fx.win.status.text, right, "still said before 3 s");
    fx.drv.idle(&mut fx.win, 20);
    assert_eq!(fx.win.status.text, "", "gone after 3 s");
}

/// 17 §4 (A1): `N` / `Shift+N` full screen move the full screen, the request carrying its target
/// display — one hop, full screen neither left nor entered again on the way; `F` stays as it is
/// and, out of full screen, `N` moves the window from the display the hop went to.
#[test]
fn pl_display_n_in_full_screen_moves_the_full_screen_to_its_target() {
    use crate::gui::display::{tests::three, Plan};
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, Some(crate::gui::Display::Current));
    fx.drv.take_viewport_commands();
    fx.key(Key::N, Modifiers::SHIFT);
    // Middle → Left.
    assert_eq!(fx.drv.moves, [Plan::FullScreen { to: 0 }]);
    assert_eq!(fx.drv.full_screen, Some(crate::gui::Display::Current));
    let commands = fx.drv.take_viewport_commands();
    assert!(
        !(commands.iter()).any(|c| matches!(c, egui::ViewportCommand::Fullscreen(_))),
        "{commands:?}"
    );
    assert_eq!(fx.win.status.text, "display 1/3 — Left 1920×1080 ×1");
    assert!(fx.drv.find_text("Crop  C").is_none(), "still full screen");
    fx.key(Key::F, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, None, "F leaves it as before");
    fx.key(Key::N, Modifiers::NONE);
    assert!(
        matches!(fx.drv.moves[..], [_, Plan::Window { to: 1, .. }]),
        "{:?}",
        fx.drv.moves
    );
}

/// 17 §4: on Wayland (no window position) a window not full screen says how the desktop moves it
/// and asks nothing; full screen still goes (the compositor is given the output).
#[test]
fn pl_display_wayland_says_how_and_still_moves_a_full_screen() {
    use crate::gui::display::{tests::three, Plan, THE_DESKTOP_MOVES_IT};
    let mut fx = open();
    fx.drv.displays = Some(three(false));
    fx.key(Key::N, Modifiers::NONE);
    assert_eq!(fx.win.status.text, THE_DESKTOP_MOVES_IT);
    assert!(fx.drv.moves.is_empty(), "{:?}", fx.drv.moves);
    fx.key(Key::F, Modifiers::NONE);
    fx.key(Key::N, Modifiers::NONE);
    assert_eq!(fx.drv.moves, [Plan::FullScreen { to: 2 }]);
}

/// 17 §4: with one display `N` and `Shift+N` say `one display` and ask nothing, full screen or not
/// (Mutation: the one-display guard off — a move to the display it is on — this test fails). An
/// empty list (winit may give none) and a pass the shell read none for: nothing, no panic.
#[test]
fn pl_display_one_display_says_so_and_moves_nothing() {
    use crate::gui::display::{tests::one, Displays, ONE_DISPLAY};
    let mut fx = open();
    fx.drv.displays = Some(one());
    for full in [false, true] {
        if full {
            fx.key(Key::F, Modifiers::NONE);
        }
        for mods in [Modifiers::NONE, Modifiers::SHIFT] {
            fx.win.status = Status::info("before");
            fx.key(Key::N, mods);
            assert_eq!(fx.win.status.text, ONE_DISPLAY, "full {full}, {mods:?}");
        }
    }
    assert!(fx.drv.moves.is_empty(), "{:?}", fx.drv.moves);
    assert_eq!(fx.drv.full_screen, Some(crate::gui::Display::Current));
    for displays in [Some(Displays::default()), None] {
        fx.drv.displays = displays;
        fx.win.status = Status::info("before");
        fx.key(Key::N, Modifiers::NONE);
        fx.key(Key::N, Modifiers::SHIFT);
        assert_eq!(fx.win.status.text, "before");
    }
    assert!(fx.drv.moves.is_empty(), "{:?}", fx.drv.moves);
}

/// 17 §3 rule 5: exactly `N` and `Shift+N` — with Cmd/Ctrl or Alt it is another key — and a held
/// key moves once: its auto-repeat is not a press.
#[test]
fn pl_display_only_the_exact_keys_and_a_held_one_once() {
    use crate::gui::display::tests::three;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    for mods in [
        Modifiers::COMMAND,
        Modifiers::ALT,
        Modifiers::SHIFT | Modifiers::ALT,
        Modifiers::SHIFT | Modifiers::COMMAND,
    ] {
        fx.key(Key::N, mods);
    }
    assert!(fx.drv.moves.is_empty(), "{:?}", fx.drv.moves);
    let held = |repeat| egui::Event::Key {
        key: Key::N,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    fx.drv
        .frame(&mut fx.win, vec![held(false)], Modifiers::NONE);
    for _ in 0..5 {
        fx.drv.frame(&mut fx.win, vec![held(true)], Modifiers::NONE);
    }
    fx.drv
        .frame(&mut fx.win, vec![key_up(Key::N)], Modifiers::NONE);
    assert_eq!(fx.drv.moves.len(), 1, "{:?}", fx.drv.moves);
}

/// 17 §7 A8: the key help says `N` / `Shift+N` and that they are the window's, in a window of its
/// own and hosted — one text, the terminal's the same (T27).
#[test]
fn pl_display_the_help_says_the_display_keys() {
    let line = crate::gui::display::key_line();
    for one in [true, false] {
        let lines = key_lines(one);
        let at = lines.iter().position(|l| *l == line).expect("the line");
        assert_eq!(lines[at - 1].0, "F", "after full screen's");
    }
    assert!(line.1.ends_with("(in the window)"));
}

/// 17 §4: an image that does not decode, reached by ← / →, takes the keys too — full screen or
/// not — its status row naming the display after its reason.
#[test]
fn pl_display_a_broken_image_moves_too() {
    use crate::gui::display::{tests::three, Plan};
    let mut win = Broken::new("host:/b.png".into(), "not a picture".into());
    let mut drv = Driver::new(800.0, 500.0);
    drv.displays = Some(three(true));
    drv.key(&mut win, Key::F, Modifiers::NONE);
    drv.key(&mut win, Key::N, Modifiers::NONE);
    assert_eq!(drv.moves, [Plan::FullScreen { to: 2 }]);
    let row = drv.text_starting_with("host:/b.png").unwrap_or_default();
    assert!(row.contains("not a picture · display 3/3 — Right"), "{row}");
}

/// 17 §4: a full screen moved and then left by `F` puts the window back, once, centred on the
/// display it is on, at the frame it had as full screen was entered — on X11 (a window placeable,
/// not macOS), where winit would put it at the corner of the display it came from. `F`, `F` without
/// a move does not, nor the next `F`, `F` after it; macOS and Wayland never do (Mutation: the move
/// not remembered — this test fails).
#[test]
fn pl_display_leaving_a_moved_full_screen_on_x11_puts_the_window_back() {
    use crate::gui::display::{tests::three, Placed};
    let back = Placed {
        at: (2560.0 + 780.0, 370.0),
        inner: None,
    };
    for (placeable, macos, rehomed) in [
        (true, false, vec![back]),
        (true, true, vec![]),
        (false, false, vec![]),
    ] {
        let mut fx = open();
        fx.drv.displays = Some(three(placeable));
        fx.drv.macos = macos;
        let platform = format!("placeable {placeable}, macOS {macos}");
        fx.key(Key::F, Modifiers::NONE);
        fx.key(Key::F, Modifiers::NONE);
        assert!(fx.drv.rehomed.is_empty(), "F, F: no move ({platform})");
        fx.key(Key::F, Modifiers::NONE);
        fx.key(Key::N, Modifiers::NONE);
        fx.key(Key::F, Modifiers::NONE);
        assert_eq!(fx.drv.full_screen, None);
        assert_eq!(fx.drv.rehomed, rehomed, "{platform}");
        fx.key(Key::F, Modifiers::NONE);
        fx.key(Key::F, Modifiers::NONE);
        assert_eq!(fx.drv.rehomed, rehomed, "once ({platform})");
    }
}

/// 17 §4: a full screen moved on X11 and then closed leaves full screen as the window goes, and
/// puts nothing back — the shell's sequence (`display::carry`), which the kit runs (Mutation: the
/// close filter dropped — the window put back as it closes — this test fails).
#[test]
fn pl_display_closing_a_moved_full_screen_puts_nothing_back() {
    use crate::gui::display::{tests::three, Plan};
    let mut fx = open();
    fx.drv.as_shell();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::NONE);
    fx.key(Key::N, Modifiers::NONE);
    assert_eq!(fx.drv.moves, [Plan::FullScreen { to: 2 }]);
    fx.key(Key::W, command(false));
    assert!(fx.drv.window_closed, "Cmd/Ctrl+W closed it");
    assert_eq!(fx.drv.full_screen, None, "left as it closed");
    assert!(fx.drv.rehomed.is_empty(), "{:?}", fx.drv.rehomed);
}

/// Where a picture of 240×160 is drawn over [`three`]'s displays (7040×1440 points from -1920):
/// ×9, 2160×1440 from 520 — in the middle display's (the window's) points.
///
/// [`three`]: crate::gui::display::tests::three
fn spanned_on_the_middle() -> Rect {
    Rect::from_min_max(Pos2::new(520.0, 0.0), Pos2::new(2680.0, 1440.0))
}

/// The displays and places of the span's viewports the last pass asked for.
fn viewports(drv: &Driver) -> Vec<(usize, crate::gui::display::Place)> {
    (drv.spans.iter())
        .map(|v| (v.slice.display, v.place))
        .collect()
}

/// 17 §4 (PL-span, A1): `Shift+F` spans the three displays — full screen asked over every display,
/// the status row naming the displays' box; the window draws its own display's slice of the
/// picture contained in that box, a borderless viewport over each other display (macOS: its
/// points) its slice of the same texture — the left one none of it: the picture is in the box's
/// middle. `Shift+F` again: full screen on the window's display, no viewport left, and the
/// window's full screen neither left nor entered again on the way; `F` then leaves it.
#[test]
fn pl_span_shift_f_spans_every_display_and_back() {
    use crate::gui::display::{tests::three, Place};
    use crate::gui::Display;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.drv.macos = true;
    fx.drv.take_viewport_commands();
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.full_screen, Some(Display::Span));
    let words = "span: 3 displays — 7040×1440";
    assert_eq!(fx.win.status.text, words);
    assert!(fx.drv.find_text(words).is_some(), "on the status row");
    assert_eq!(fx.win.map.unwrap().disp, spanned_on_the_middle());
    let over = |x: f32, w: f32, h: f32| Place::Over {
        at: Pos2::new(x, 0.0),
        size: Vec2::new(w, h),
    };
    let left = (0, over(-1920.0, 1920.0, 1080.0));
    let right = (2, over(2560.0, 2560.0, 1440.0));
    assert_eq!(viewports(&fx.drv), [left, right]);
    let tex = fx.win.tex.as_ref().expect("the texture").id();
    assert!(fx.drv.spans.iter().all(|v| v.tex == Some(tex)));
    assert_eq!(
        fx.drv.spans[0].slice.part, None,
        "the left display: none of it"
    );
    let part = fx.drv.spans[1]
        .slice
        .part
        .expect("the right display's part");
    let dest = Rect::from_min_max(Pos2::ZERO, Pos2::new(120.0, 1440.0));
    assert_eq!(part.dest, dest, "its first 120 points");
    assert!((part.source.min.x - 2040.0 / 9.0).abs() < 1e-3, "{part:?}");
    assert_eq!(part.source.max, Pos2::new(240.0, 160.0));
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    assert!(fx.drv.spans.is_empty(), "{:?}", fx.drv.spans);
    let commands = fx.drv.take_viewport_commands();
    let full: Vec<_> = (commands.iter())
        .filter(|c| matches!(c, egui::ViewportCommand::Fullscreen(_)))
        .collect();
    assert_eq!(full, [&egui::ViewportCommand::Fullscreen(true)]);
    fx.key(Key::F, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, None);
}

/// 17 §4: Esc leaves the span first — full screen stays, on the window's display — then full
/// screen; `F` leaves both at once; from full screen `Shift+F` spans as from the window.
#[test]
fn pl_span_esc_leaves_the_span_then_full_screen() {
    use crate::gui::display::tests::three;
    use crate::gui::Display;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::SHIFT);
    fx.key(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    assert!(fx.drv.spans.is_empty());
    fx.key(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, None);
    fx.key(Key::F, Modifiers::NONE);
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.full_screen, Some(Display::Span));
    assert_eq!(fx.drv.spans.len(), 2);
    fx.key(Key::F, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, None, "F leaves span and full screen");
    assert!(fx.drv.spans.is_empty());
}

/// 17 §4: with one display `Shift+F` says `one display` and nothing else — no full screen asked,
/// none changed, no viewport — in the window and in full screen (Mutation: the one-display guard
/// off, a span entered over one display — this test fails); with no list (a pass the shell read
/// none for) or an empty one it does nothing.
#[test]
fn pl_span_one_display_says_so() {
    use crate::gui::display::{tests::one, Displays, ONE_DISPLAY};
    use crate::gui::Display;
    let mut fx = open();
    fx.drv.displays = Some(one());
    for full in [false, true] {
        if full {
            fx.key(Key::F, Modifiers::NONE);
        }
        fx.win.status = Status::info("before");
        fx.key(Key::F, Modifiers::SHIFT);
        assert_eq!(fx.win.status.text, ONE_DISPLAY, "full {full}");
        let expected = full.then_some(Display::Current);
        assert_eq!(fx.drv.full_screen, expected, "full {full}");
        assert!(fx.drv.spans.is_empty());
    }
    for displays in [Some(Displays::default()), None] {
        fx.drv.displays = displays;
        fx.win.status = Status::info("before");
        fx.key(Key::F, Modifiers::SHIFT);
        assert_eq!(fx.win.status.text, "before");
        assert_eq!(fx.drv.full_screen, Some(Display::Current));
    }
}

/// 17 §4: a terminal has no span (window-only): `Shift+F` there asks nothing; a window that spans,
/// carried into a terminal (F12), keeps full screen there but not the span — one Esc leaves it.
#[test]
fn pl_span_a_terminal_does_nothing() {
    use crate::gui::display::tests::three;
    use crate::gui::Display;
    let mut fx = open();
    crate::gui::mark_terminal(&fx.drv.ctx);
    fx.drv.displays = Some(three(true));
    fx.win.status = Status::info("before");
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.full_screen, None);
    assert!(fx.drv.spans.is_empty());
    assert_eq!(fx.win.status.text, "before");
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.full_screen, Some(Display::Span));
    crate::gui::mark_terminal(&fx.drv.ctx);
    fx.drv.idle(&mut fx.win, 1);
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    assert!(fx.drv.spans.is_empty());
    fx.key(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.drv.full_screen, None);
}

/// 17 §4: a window closed while it spans leaves the span and full screen in the pass the close
/// goes through (`full_screen_after`, through `display::carry`) — no viewport left.
#[test]
fn pl_span_closing_leaves_no_viewport() {
    use crate::gui::display::tests::three;
    let mut fx = open();
    fx.drv.as_shell();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.spans.len(), 2);
    fx.key(Key::W, command(false));
    assert!(fx.drv.window_closed);
    assert_eq!(fx.drv.full_screen, None);
    assert!(fx.drv.spans.is_empty(), "{:?}", fx.drv.spans);
}

/// 17 §4: the span follows the list as displays go — one unplugged, it is laid out again over the
/// two left (one viewport, the window's slice moved); one display left, the span ends and full
/// screen stays on the window's display, `one display` said; an empty list the same — no panic.
#[test]
fn pl_span_follows_the_displays_as_they_go() {
    use crate::gui::display::{tests::one, tests::three, Displays, ONE_DISPLAY};
    use crate::gui::Display;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.spans.len(), 2);
    // Left unplugged: Middle (the window's) and Right, 5120×1440 from 0 — the picture ×9 from 1480.
    let mut two = three(true);
    two.list.remove(0);
    two.current = Some(0);
    fx.drv.displays = Some(two);
    fx.drv.idle(&mut fx.win, 2);
    assert_eq!(fx.drv.full_screen, Some(Display::Span));
    assert_eq!(fx.drv.spans.len(), 1);
    assert_eq!(fx.drv.spans[0].slice.display, 1);
    let disp = Rect::from_min_max(Pos2::new(1480.0, 0.0), Pos2::new(3640.0, 1440.0));
    assert_eq!(fx.win.map.unwrap().disp, disp);
    fx.drv.displays = Some(one());
    fx.drv.idle(&mut fx.win, 2);
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    assert!(fx.drv.spans.is_empty());
    assert_eq!(fx.win.status.text, ONE_DISPLAY);
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.full_screen, Some(Display::Span));
    fx.drv.displays = Some(Displays::default());
    fx.drv.idle(&mut fx.win, 2);
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    assert!(fx.drv.spans.is_empty());
}

/// 17 §4: input from any display — `Shift+F` or Esc typed in one of the span's viewports reaches
/// the window as its own, and leaves the span.
#[test]
fn pl_span_keys_from_a_viewport_leave_it() {
    use crate::gui::display::tests::three;
    use crate::gui::Display;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    for (key, mods) in [(Key::F, Modifiers::SHIFT), (Key::Escape, Modifiers::NONE)] {
        fx.key(Key::F, Modifiers::SHIFT);
        assert_eq!(fx.drv.full_screen, Some(Display::Span));
        fx.drv.key_in_span(&mut fx.win, key, mods);
        assert_eq!(fx.drv.full_screen, Some(Display::Current), "{key:?}");
        assert!(fx.drv.spans.is_empty());
    }
}

/// 17 §4: while it spans there is no other display to go to — `N` / `Shift+N` say so and move
/// nothing.
#[test]
fn pl_span_n_moves_nothing_while_it_spans() {
    use crate::gui::display::{tests::three, SPANNING};
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::SHIFT);
    for mods in [Modifiers::NONE, Modifiers::SHIFT] {
        fx.key(Key::N, mods);
        assert_eq!(fx.win.status.text, SPANNING);
    }
    assert!(fx.drv.moves.is_empty(), "{:?}", fx.drv.moves);
    assert_eq!(fx.drv.full_screen, Some(crate::gui::Display::Span));
}

/// 17 §4: a span shows the whole picture whatever the view — a zoom made before is not the
/// span's (the window's slice is the span's, not the zoom's), and `+` does nothing while it spans;
/// the view is the window's again after it.
#[test]
fn pl_span_shows_the_whole_picture_whatever_the_view() {
    use crate::gui::display::tests::three;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::Plus, Modifiers::NONE);
    let zoomed = fx.win.view;
    assert!(zoomed.scale.is_some(), "{zoomed:?}");
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.win.map.unwrap().disp, spanned_on_the_middle());
    fx.key(Key::Plus, Modifiers::NONE);
    assert_eq!(fx.win.view, zoomed, "+ does nothing in a span");
    assert_eq!(fx.win.map.unwrap().disp, spanned_on_the_middle());
    fx.key(Key::F, Modifiers::SHIFT);
    assert_ne!(fx.win.map.unwrap().disp, spanned_on_the_middle());
}

/// 17 §4 (the shared sequence, `display::carry`): going to and from the span is no change of the
/// window's full screen — on X11, `F`, `N`, `Shift+F`, `Shift+F`, `F` enters once, leaves once
/// and puts the window back once, the move remembered across the span (Mutation: the span taken
/// for a change of full screen — entered again, the move forgotten — this test fails).
#[test]
fn pl_span_is_no_change_of_full_screen() {
    use crate::gui::display::tests::three;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.drv.take_viewport_commands();
    for (key, mods) in [
        (Key::F, Modifiers::NONE),
        (Key::N, Modifiers::NONE),
        (Key::F, Modifiers::SHIFT),
        (Key::F, Modifiers::SHIFT),
        (Key::F, Modifiers::NONE),
    ] {
        fx.key(key, mods);
    }
    let commands = fx.drv.take_viewport_commands();
    let full: Vec<_> = (commands.iter())
        .filter(|c| matches!(c, egui::ViewportCommand::Fullscreen(_)))
        .cloned()
        .collect();
    use egui::ViewportCommand::Fullscreen;
    assert_eq!(full, [Fullscreen(true), Fullscreen(false)]);
    assert_eq!(fx.drv.rehomed.len(), 1, "{:?}", fx.drv.rehomed);
}

/// 17 §7 A8: the key help says `Shift+F` after `N · Shift+N`, and that it is the window's.
#[test]
fn pl_span_the_help_says_shift_f() {
    use crate::gui::display::{key_line, span_line};
    for one in [true, false] {
        let lines = key_lines(one);
        let at = lines
            .iter()
            .position(|l| *l == key_line())
            .expect("N's line");
        assert_eq!(lines[at + 1], span_line());
    }
}

/// 17 §4 (fix round 1, X11 and Wayland): a span's viewports are their displays' — three displays,
/// the window on the left one: the middle one unplugged, the right one keeps its own viewport and
/// is put on its display again (its place in the list changed), no viewport left for the middle
/// one; plugged in again, each display its own viewport, both put on their displays — never two
/// on one (Mutation: viewports by their place in the list — this test fails).
#[test]
fn pl_span_a_display_unplugged_keeps_each_viewport_its_own() {
    use crate::gui::display::tests::three;
    let mut fx = open();
    let mut all = three(false);
    all.current = Some(0);
    fx.drv.displays = Some(all.clone());
    fx.key(Key::F, Modifiers::SHIFT);
    let ids: Vec<_> = fx.drv.spans.iter().map(|v| v.id).collect();
    let [middle, right] = ids[..] else {
        panic!("{:?}", fx.drv.spans)
    };
    let mut two = all.clone();
    two.list.remove(1);
    fx.drv.displays = Some(two);
    fx.drv.idle(&mut fx.win, 1);
    let now: Vec<_> = fx
        .drv
        .spans
        .iter()
        .map(|v| (v.id, v.slice.display))
        .collect();
    assert_eq!(now, [(right, 1)], "the right display's own viewport");
    assert_eq!(fx.drv.retargeted, [right], "put on its display again");
    fx.drv.idle(&mut fx.win, 1);
    assert!(fx.drv.retargeted.is_empty(), "once");
    fx.drv.displays = Some(all);
    fx.drv.idle(&mut fx.win, 1);
    let now: Vec<_> = fx
        .drv
        .spans
        .iter()
        .map(|v| (v.id, v.slice.display))
        .collect();
    assert_eq!(now, [(middle, 1), (right, 2)]);
    assert_eq!(fx.drv.retargeted, [middle, right]);
}

/// 17 §4 (fix round 1, Wayland at 150 %): the laptop's output listed 1920×1080 points, measured
/// 2560×1440 by the span's viewport full screen on it — from the pass after, the span is laid out
/// on what was measured: the viewport's slice 2560×1440, the window's own slice from the 4480×1440
/// box (×9: 2160×1440 from 1160, its display at 2560). Until measured, the listed room
/// (Mutation: what was measured not given to the list — this test fails).
#[test]
fn pl_span_lays_out_on_what_was_measured() {
    use crate::gui::display::tests::wayland_at_150;
    let mut fx = open();
    let listed = wayland_at_150();
    let laptop = listed.list[0].key();
    fx.drv.displays = Some(listed);
    fx.drv.screens = vec![(laptop, Vec2::new(2560.0, 1440.0))];
    fx.drv
        .frame(&mut fx.win, vec![shift_f(true)], Modifiers::SHIFT);
    assert_eq!(fx.drv.full_screen, Some(crate::gui::Display::Span));
    assert_eq!(
        fx.drv.spans[0].slice.size,
        Vec2::new(1920.0, 1080.0),
        "as listed"
    );
    fx.drv.idle(&mut fx.win, 1);
    let slice = &fx.drv.spans[0].slice;
    assert_eq!(slice.size, Vec2::new(2560.0, 1440.0), "as measured");
    assert_eq!(
        slice.area,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(2560.0, 1440.0))
    );
    let disp = Rect::from_min_max(Pos2::new(-1400.0, 0.0), Pos2::new(760.0, 1440.0));
    assert_eq!(fx.win.map.unwrap().disp, disp, "the window's slice");
    // Measured again at another size (the scale changed): laid out on that from the next pass.
    fx.drv.screens = vec![(laptop, Vec2::new(2400.0, 1350.0))];
    fx.drv.idle(&mut fx.win, 2);
    assert_eq!(fx.drv.spans[0].slice.size, Vec2::new(2400.0, 1350.0));
    // Another resolution (2880×1800 pixels, another key) with no report yet: as listed.
    let mut other = wayland_at_150();
    other.list[0].size = [2880, 1800];
    fx.drv.displays = Some(other);
    fx.drv.idle(&mut fx.win, 1);
    assert_eq!(
        fx.drv.spans[0].slice.size,
        Vec2::new(1440.0, 900.0),
        "no stale room"
    );
}

/// 17 §4 (fix round 2): winit's list of monitors is read only for a span's viewport full screen
/// on a monitor — never for macOS's (placed over their displays' points), nor in a pass without a
/// span (every pass of every window runs the shell's span step) — and no more once the span is
/// left (Mutation: winit's list read for every viewport — macOS's too — this test fails).
#[test]
fn pl_span_reads_winits_list_only_for_viewports_on_a_monitor() {
    use crate::gui::display::tests::three;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::NONE);
    fx.key(Key::F, Modifiers::NONE);
    assert_eq!(fx.drv.winit_lists, 0, "no span");
    fx.drv.macos = true;
    fx.key(Key::F, Modifiers::SHIFT);
    assert_eq!(fx.drv.spans.len(), 2);
    assert_eq!(fx.drv.winit_lists, 0, "macOS: placed over its points");
    fx.key(Key::F, Modifiers::SHIFT);
    fx.drv.macos = false;
    fx.key(Key::F, Modifiers::SHIFT);
    assert!(
        fx.drv.winit_lists > 0,
        "elsewhere: full screen on a monitor"
    );
    fx.key(Key::F, Modifiers::SHIFT);
    let read = fx.drv.winit_lists;
    fx.drv.idle(&mut fx.win, 3);
    assert_eq!(fx.drv.winit_lists, read, "none after the span");
}

/// `Shift+F` pressed, as egui-winit sends it.
fn shift_f(pressed: bool) -> egui::Event {
    egui::Event::Key {
        key: Key::F,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    }
}

/// 17 §4 (fix round 1): the F-keys typed in a span's viewport are the window's — F12 there asks
/// the window's switch, Cmd/Ctrl+1 there is the window's F1 (the shell's own input hook makes it,
/// in the window's pass) — and the key help is the window's alone: a viewport's pass draws none of
/// it (Mutation: the shell's input hook and pass hooks run in a viewport's pass too — F12 taken
/// there, the help drawn on every display — this test fails).
#[test]
fn pl_span_f_keys_typed_in_a_viewport_are_the_windows() {
    use crate::gui::display::tests::three;
    let mut fx = open();
    fx.drv.displays = Some(three(true));
    fx.key(Key::F, Modifiers::SHIFT);
    let f12 = egui::Event::Key {
        key: Key::F12,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let (reached, _) = fx.drv.span_pass(vec![f12.clone()]);
    assert_eq!(reached, [f12], "F12 reaches the window as typed");
    fx.drv.frame(&mut fx.win, reached, Modifiers::NONE);
    assert!(
        crate::gui::switch_asked(&fx.drv.ctx),
        "the window's switch asked"
    );
    fx.drv.idle(&mut fx.win, 1);
    assert!(!crate::gui::help::is_open(&fx.drv.ctx));
    fx.drv.key_in_span(&mut fx.win, Key::Num1, command(false));
    assert!(
        crate::gui::help::is_open(&fx.drv.ctx),
        "Cmd/Ctrl+1 there: F1"
    );
    let (_, shapes) = fx.drv.span_pass(vec![]);
    assert_eq!(shapes, 0, "no help drawn in a viewport");
    assert!(fx.drv.find_text("Keys").is_some(), "the window's help");
}
