//! VW-orient in the image window (owner messages 35–38, research E): `R` / `L` turn the picture
//! a quarter as an edit — the unsaved mark, Undo / Redo, the journal and Restore; turned back it
//! is the file's again — and Save writes a turn alone the standard way per format: a JPEG's or a
//! TIFF's orientation tag, nothing else of the file changed; PNG, WebP, GIF and BMP pixels turned
//! exactly; a turn with any other edit re-encoded upright.

use super::edit_tests::{current, journal_dirs, window_on};
use super::orient::tests::{mpo, mpo_of, quadrants, Layout};
use super::*;
use crate::gui::testkit::{command, Driver};
use eframe::egui::{Event, Key, Modifiers};
use image::metadata::Orientation;
use image::{GenericImageView, Rgba};

fn bytes(format: ImageFormat) -> Vec<u8> {
    encode(&DynamicImage::ImageRgba8(quadrants()), format, None, None)
        .unwrap()
        .bytes
}

/// A JPEG of the fixture whose Exif holds the orientation `value` and a description.
pub(super) fn jpeg_tagged(value: u8) -> Vec<u8> {
    jpeg_orientation_entry([0, 3, 0, 0, 0, 1, 0, value, 0, 0])
}

/// A JPEG of the fixture whose Exif IFD0 holds a description and an orientation entry of these
/// ten bytes (type, count, value as stored, big-endian).
fn jpeg_orientation_entry(entry: [u8; 10]) -> Vec<u8> {
    let mut t = b"MM\0*".to_vec();
    t.extend_from_slice(&8u32.to_be_bytes());
    t.extend_from_slice(&2u16.to_be_bytes());
    // ImageDescription "hi!" inline, then the orientation: tags ascending.
    t.extend_from_slice(&[0x01, 0x0E, 0, 2, 0, 0, 0, 4]);
    t.extend_from_slice(b"hi!\0");
    t.extend_from_slice(&[0x01, 0x12]);
    t.extend_from_slice(&entry);
    t.extend_from_slice(&0u32.to_be_bytes());
    let rgb = DynamicImage::ImageRgba8(quadrants()).to_rgb8();
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95);
    enc.set_exif_metadata(t).unwrap();
    enc.write_image(rgb.as_raw(), 64, 32, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn orientation(bytes: &[u8]) -> Orientation {
    orientation_of(bytes).expect("an orientation the crate reads")
}

fn changed(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len(), "the same length");
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

fn sos(b: &[u8]) -> usize {
    (2..b.len() - 1)
        .find(|&i| b[i] == 0xFF && b[i + 1] == 0xDA)
        .unwrap()
}

fn cw(img: &DynamicImage, quarters: u8) -> DynamicImage {
    turned_pixels(img, quarters)
}

/// R then L, and four R, leave the file's own picture: nothing to save. Two R are 180°. Each
/// turn is one undo step, and its size is the turned one.
#[test]
fn r_then_l_and_four_r_are_the_file_again() {
    let mut doc = Doc::decode(&bytes(ImageFormat::Png)).unwrap();
    let original = doc.img.clone();
    doc.turn(1).unwrap();
    assert_eq!(doc.size(), (32, 64));
    assert!(doc.dirty() && doc.unsaved());
    assert_eq!(doc.turned(), 1);
    assert_eq!(doc.img, cw(&original, 1));
    doc.turn(3).unwrap();
    assert!(!doc.dirty(), "R then L");
    assert_eq!(doc.turned(), 0);
    assert_eq!(doc.img, original);
    for n in 1..=4 {
        doc.turn(1).unwrap();
        assert_eq!(doc.dirty(), n != 4, "{n} R");
    }
    doc.turn(1).unwrap();
    doc.turn(1).unwrap();
    assert_eq!(doc.turned(), 2);
    assert!(doc.dirty());
    assert!(doc.undo());
    assert_eq!((doc.turned(), doc.size()), (1, (32, 64)));
    assert!(doc.undo());
    assert!(!doc.dirty(), "undone back to the file's picture");
    assert!(doc.redo());
    assert_eq!(doc.turned(), 1);
    // A turn with any other edit is not the file, whatever the turns add up to.
    doc.crop([0, 0, 10, 10]).unwrap();
    doc.turn(3).unwrap();
    assert_eq!(doc.turned(), 0);
    assert!(doc.dirty());
}

/// Each format's Save of a turn alone (research E): JPEG and TIFF by the tag — the crate reads
/// Rotate90, the image data untouched, nothing said lost — and PNG, WebP, GIF and BMP by the
/// pixels, exactly: read back with no transform, they are the original turned.
#[test]
fn a_turn_alone_is_saved_the_standard_way_in_each_format() {
    for format in [ImageFormat::Jpeg, ImageFormat::Tiff] {
        let before = bytes(format);
        let mut doc = Doc::decode(&before).unwrap();
        let upright = doc.img.clone();
        doc.turn(1).unwrap();
        assert_eq!(doc.not_kept_line(), None, "{format:?}: nothing is lost");
        let out = doc.encode().unwrap();
        assert!(out.not_kept.is_empty(), "{format:?}: {:?}", out.not_kept);
        assert_eq!(orientation(&out.bytes), Orientation::Rotate90, "{format:?}");
        let shown = Doc::decode(&out.bytes).unwrap().img;
        assert_eq!(shown, cw(&upright, 1), "{format:?}: shown turned");
        if format == ImageFormat::Jpeg {
            // No Exif before: a minimal APP1 inserted, the image data the same bytes.
            assert_eq!(&out.bytes[sos(&out.bytes)..], &before[sos(&before)..]);
        }
    }
    // A JPEG whose Exif has the tag: two bytes at most change.
    let before = jpeg_tagged(1);
    let mut doc = Doc::decode(&before).unwrap();
    doc.turn(1).unwrap();
    let out = doc.encode().unwrap().bytes;
    assert!(changed(&before, &out) <= 2, "{}", changed(&before, &out));
    assert_eq!(orientation(&out), Orientation::Rotate90);
    for format in [
        ImageFormat::Png,
        ImageFormat::WebP,
        ImageFormat::Gif,
        ImageFormat::Bmp,
    ] {
        let before = bytes(format);
        let mut doc = Doc::decode(&before).unwrap();
        let upright = doc.img.to_rgba8();
        doc.turn(1).unwrap();
        let out = doc.encode().unwrap().bytes;
        assert_eq!(orientation(&out), Orientation::NoTransforms, "{format:?}");
        let read = image::load_from_memory(&out).unwrap().to_rgba8();
        assert_eq!(
            read,
            DynamicImage::ImageRgba8(upright.clone())
                .rotate90()
                .to_rgba8(),
            "{format:?}: the pixels turned exactly"
        );
    }
}

/// All eight orientation values, R and L, by the research's table — and what the saved file
/// shows is the picture before it turned that way.
#[test]
fn every_orientation_turns_by_the_table() {
    for value in 1..=8u8 {
        let before = jpeg_tagged(value);
        for (quarters, want) in [(1, orient::turned(value, 1)), (3, orient::turned(value, 3))] {
            let mut doc = Doc::decode(&before).unwrap();
            let shown = doc.img.clone();
            doc.turn(quarters).unwrap();
            let out = doc.encode().unwrap().bytes;
            assert_eq!(
                orientation(&out),
                Orientation::from_exif(want).unwrap(),
                "{value} turned {quarters}"
            );
            assert!(changed(&before, &out) <= 2, "{value} {quarters}");
            assert_eq!(Doc::decode(&out).unwrap().img, cw(&shown, quarters));
        }
    }
}

/// A turn with a crop: re-encoded, upright (no transform), at the size the crop shows — a
/// crop 50 high, which only the turned 32×64 picture holds.
#[test]
fn a_turn_with_another_edit_is_re_encoded_upright() {
    let mut doc = Doc::decode(&jpeg_tagged(1)).unwrap();
    doc.turn(1).unwrap();
    doc.crop([0, 0, 20, 50]).unwrap();
    let out = doc.encode().unwrap().bytes;
    assert_eq!(orientation(&out), Orientation::NoTransforms);
    assert_eq!(
        image::load_from_memory(&out).unwrap().dimensions(),
        (20, 50)
    );
}

/// The journal's line for a turn, read back; a replay checks what follows against the turned
/// size.
#[test]
fn a_turn_is_a_journal_line() {
    for quarters in 1..=3 {
        let edit = Edit::Turn { quarters };
        let line = edit.line().unwrap();
        assert_eq!(line, format!("turn {quarters}"));
        assert_eq!(Edit::parse(&line, &mut |_| unreachable!()).unwrap(), edit);
    }
    for bad in ["turn 0", "turn 4", "turn x", "turn"] {
        assert!(Edit::parse(bad, &mut |_| unreachable!()).is_err(), "{bad}");
    }
    let mut doc = Doc::decode(&bytes(ImageFormat::Png)).unwrap();
    // 64×32 turned is 32×64: a crop 32 wide and 40 high fits only then.
    assert_eq!(
        doc.replay("turn 1\ncrop 0,0,32,40", &mut |_| unreachable!(), None)
            .unwrap(),
        2
    );
    assert_eq!(doc.size(), (32, 40));
    let mut doc = Doc::decode(&bytes(ImageFormat::Png)).unwrap();
    assert!(doc
        .replay("crop 0,0,32,40", &mut |_| unreachable!(), None)
        .is_err());
}

struct Fx {
    _tmp: tempfile::TempDir,
    path: PathBuf,
    cache: PathBuf,
    win: ImageWindow,
    drv: Driver,
}

fn open(name: &str, bytes: &[u8]) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let cache = tmp.path().join("cache");
    let win = window_on(&path, &cache);
    let mut fx = Fx {
        _tmp: tmp,
        path,
        cache,
        win,
        drv: Driver::new(1000.0, 700.0),
    };
    fx.drv.until(&mut fx.win, 10, |w| w.listed && w.quiet());
    fx.drv.idle(&mut fx.win, 2);
    fx
}

impl Fx {
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.drv.key(&mut self.win, key, modifiers);
    }

    fn blur(&mut self) {
        let lost = vec![Event::WindowFocused(false)];
        self.drv.frame(&mut self.win, lost, Modifiers::NONE);
        self.drv.until(&mut self.win, 10, |w| w.quiet());
        self.drv.idle(&mut self.win, 1);
    }

    fn save(&mut self) {
        let since = self.win.saves_ended;
        self.key(Key::S, command(false));
        self.drv
            .until(&mut self.win, 10, |w| w.save_ended(since) && w.quiet());
        self.drv.idle(&mut self.win, 2);
    }

    fn on_disk(&self) -> Vec<u8> {
        std::fs::read(&self.path).unwrap()
    }

    fn shows(&self, text: &str) -> bool {
        (self.drv.texts().iter()).any(|(_, _, t)| t.contains(text))
    }
}

/// `R` in the window: an unsaved edit, the status row's `90°`, kept in the journal as `turn 1`;
/// after a kill Restore turns the picture again. `L` then takes it back: the file's picture,
/// nothing unsaved, the journal gone.
#[test]
fn r_is_kept_restored_after_a_kill_and_l_takes_it_back() {
    let mut fx = open("q.png", &bytes(ImageFormat::Png));
    let upright = fx.win.doc.img.clone();
    fx.key(Key::R, Modifiers::NONE);
    assert!(fx.win.doc.unsaved(), "a turn is an edit");
    assert_eq!(fx.win.doc.img, cw(&upright, 1));
    fx.drv.idle(&mut fx.win, 1);
    assert!(fx.shows("· 90°"), "{:?}", fx.drv.texts());
    assert!(
        fx.shows("unsaved"),
        "the unsaved mark: {:?}",
        fx.drv.texts()
    );
    fx.blur();
    let dirs = journal_dirs(&fx.cache, &fx.path);
    assert_eq!(dirs.len(), 1);
    assert_eq!(current(&dirs[0]).edits, "turn 1");
    // A kill, and the next open.
    let next = window_on(&fx.path, &fx.cache);
    drop(std::mem::replace(&mut fx.win, next));
    fx.drv = Driver::new(1000.0, 700.0);
    fx.drv.until(&mut fx.win, 10, |w| !w.rows.is_empty());
    fx.drv.idle(&mut fx.win, 2);
    fx.drv.click_text(&mut fx.win, "Restore");
    fx.drv.idle(&mut fx.win, 2);
    assert_eq!(fx.win.doc.img, cw(&upright, 1), "restored turned");
    assert!(fx.win.doc.unsaved());
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(fx.win.doc.img, upright);
    assert!(!fx.win.doc.unsaved(), "R then L: the file's picture");
    fx.drv.idle(&mut fx.win, 1);
    assert!(!fx.shows("· 90°"), "no turn said");
    fx.drv
        .until(&mut fx.win, 10, |w| w.quiet() && !w.keeper.holds());
    assert!(
        journal_dirs(&fx.cache, &fx.path).is_empty(),
        "nothing left to restore"
    );
}

/// A JPEG's Save of a turn writes its tag, and the next Saves write on what the file is then:
/// R, Save — two bytes; Undo, Save — the original bytes again; crop, Save — re-encoded; R, Save —
/// that file's tag, two bytes again.
#[test]
fn a_jpegs_turns_are_saved_on_the_file_as_it_is_each_time() {
    let original = jpeg_tagged(1);
    let mut fx = open("q.jpg", &original);
    fx.key(Key::R, Modifiers::NONE);
    fx.drv.idle(&mut fx.win, 1);
    assert!(
        !fx.shows("Save will not keep"),
        "a turn alone loses nothing"
    );
    fx.save();
    let first = fx.on_disk();
    assert!(changed(&original, &first) <= 2);
    assert_eq!(orientation(&first), Orientation::Rotate90);
    assert!(!fx.win.doc.dirty());
    fx.key(Key::Z, command(false));
    assert!(fx.win.doc.dirty(), "undone past the save");
    fx.save();
    assert_eq!(
        fx.on_disk(),
        original,
        "the tag back to 1: the original bytes"
    );
    fx.win.sel.set([0, 0, 40, 20]);
    fx.drv.idle(&mut fx.win, 1);
    fx.key(Key::C, Modifiers::NONE);
    fx.save();
    let cropped = fx.on_disk();
    assert_eq!(orientation(&cropped), Orientation::NoTransforms);
    let shown = fx.win.doc.img.clone();
    fx.key(Key::R, Modifiers::NONE);
    fx.save();
    let last = fx.on_disk();
    assert!(changed(&cropped, &last) <= 2, "the cropped file's tag");
    assert_eq!(orientation(&last), Orientation::Rotate90);
    assert_eq!(Doc::decode(&last).unwrap().img, cw(&shown, 1));
}

/// Shift+L (the video's loop), Cmd/Ctrl+R and a held R's repeats turn nothing.
#[test]
fn only_plain_r_and_l_turn_and_a_held_one_turns_once() {
    let mut fx = open("q.png", &bytes(ImageFormat::Png));
    fx.key(Key::L, Modifiers::SHIFT);
    fx.key(Key::R, command(false));
    fx.key(Key::L, Modifiers::ALT);
    assert_eq!(fx.win.doc.turned(), 0);
    let press = |repeat| Event::Key {
        key: Key::R,
        physical_key: Some(Key::R),
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    // The press, then its auto-repeats in the passes after it.
    for repeat in [false, true, true] {
        fx.drv
            .frame(&mut fx.win, vec![press(repeat)], Modifiers::NONE);
    }
    assert_eq!(fx.win.doc.turned(), 1);
}

/// Message 36: an animated GIF (read-only) still turns — on screen only: nothing unsaved, no
/// Save; the status row says the turn.
#[test]
fn a_read_only_picture_turns_on_screen_only() {
    let frame = |c: u8| image::Frame::new(image::RgbaImage::from_pixel(8, 4, Rgba([c, 0, 0, 255])));
    let mut gif = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
        enc.encode_frames([frame(10), frame(200)]).unwrap();
    }
    let mut fx = open("a.gif", &gif);
    assert!(fx.win.doc.read_only.is_some());
    fx.key(Key::R, Modifiers::NONE);
    assert_eq!(fx.win.doc.size(), (4, 8));
    assert_eq!(fx.win.doc.turned(), 1);
    assert!(!fx.win.doc.unsaved());
    fx.drv.idle(&mut fx.win, 1);
    assert!(fx.shows("· 90°"), "{:?}", fx.drv.texts());
    assert!(
        fx.win.status.text.contains("on screen only"),
        "{}",
        fx.win.status.text
    );
}

/// Over SFTP (this machine's own `sftp-server`; skipped with a note without one): a remote
/// JPEG's R and Save take the remote route Save takes for any edit, and what lands is the file
/// with its tag turned — two bytes at most.
#[test]
fn a_remote_jpegs_turn_lands_as_its_tag() {
    use crate::remote::{RemoteFs, SftpRemote};
    let Some(mut fs) = SftpRemote::local_server() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("remote.jpg");
    let original = jpeg_tagged(1);
    std::fs::write(&path, &original).unwrap();
    let abs = path.to_str().unwrap().to_string();
    let at = fs.stat(&abs).unwrap();
    let origin = Origin::new(Box::new(fs), None, Some("host".into()), abs, at);
    let file = ImageFile::new(origin, original.clone(), &tmp.path().join("cache"));
    let doc = Doc::decode(file.original()).unwrap();
    let win = ImageWindow::new(file, doc, Selection::default(), DEFAULT_BLOCK, Vec::new());
    let mut fx = Fx {
        path,
        cache: tmp.path().join("cache"),
        _tmp: tmp,
        win,
        drv: Driver::new(1000.0, 700.0),
    };
    fx.drv.until(&mut fx.win, 10, |w| w.listed && w.quiet());
    fx.key(Key::R, Modifiers::NONE);
    fx.save();
    let landed = fx.on_disk();
    assert!(changed(&original, &landed) <= 2, "{}", fx.win.status.text);
    assert_eq!(orientation(&landed), Orientation::Rotate90);
    assert!(!fx.win.doc.dirty());
}

/// The rule that makes R then L clean is the picture's, not the turn's: any Undo back to the file's
/// own picture leaves nothing unsaved — Save off, the journal gone — and Redo brings the edit
/// back, kept again.
#[test]
fn undo_back_to_the_files_picture_is_clean_and_redo_keeps_again() {
    let mut fx = open("q.png", &bytes(ImageFormat::Png));
    fx.win.sel.set([0, 0, 20, 10]);
    fx.drv.idle(&mut fx.win, 1);
    fx.key(Key::C, Modifiers::NONE);
    fx.blur();
    assert_eq!(journal_dirs(&fx.cache, &fx.path).len(), 1, "the crop kept");
    fx.key(Key::Z, command(false));
    assert!(!fx.win.doc.unsaved(), "back at the file");
    fx.drv
        .until(&mut fx.win, 10, |w| w.quiet() && !w.keeper.holds());
    assert!(journal_dirs(&fx.cache, &fx.path).is_empty());
    fx.key(Key::Z, command(true));
    assert!(fx.win.doc.unsaved(), "redone");
    fx.blur();
    let dirs = journal_dirs(&fx.cache, &fx.path);
    assert_eq!(dirs.len(), 1, "kept again");
    assert_eq!(current(&dirs[0]).edits, "crop 0,0,20,10");
}

/// The read-back on the pixel route (a turn with another edit, or any edit) passes what today's
/// Save writes: a JPEG, a TIFF, a PNG and a WebP that carry orientation 6, cropped, encode upright.
#[test]
fn an_edit_of_a_picture_that_was_turned_by_its_tag_saves_upright() {
    let six = || {
        let mut t = b"MM\0*".to_vec();
        t.extend_from_slice(&8u32.to_be_bytes());
        t.extend_from_slice(&1u16.to_be_bytes());
        t.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0]);
        t.extend_from_slice(&0u32.to_be_bytes());
        t
    };
    let tiff = {
        let plain = bytes(ImageFormat::Tiff);
        let at = orient::tagged(&plain, ImageFormat::Tiff).unwrap();
        orient::write(&plain, at, 6).unwrap()
    };
    let with_exif = |format: ImageFormat| {
        let img = DynamicImage::ImageRgba8(quadrants());
        let mut out = Vec::new();
        match format {
            ImageFormat::Png => {
                let mut enc = image::codecs::png::PngEncoder::new(&mut out);
                enc.set_exif_metadata(six()).unwrap();
                img.write_with_encoder(enc).unwrap();
            }
            _ => {
                let mut enc = image::codecs::webp::WebPEncoder::new_lossless(&mut out);
                enc.set_exif_metadata(six()).unwrap();
                img.write_with_encoder(enc).unwrap();
            }
        }
        out
    };
    for (name, source) in [
        ("JPEG", jpeg_tagged(6)),
        ("TIFF", tiff),
        ("PNG", with_exif(ImageFormat::Png)),
        ("WebP", with_exif(ImageFormat::WebP)),
    ] {
        assert_eq!(orientation(&source), Orientation::Rotate90, "{name}");
        let mut doc = Doc::decode(&source).unwrap();
        assert_eq!(doc.size(), (32, 64), "{name}: shown turned");
        doc.crop([0, 0, 20, 50]).unwrap();
        let out = doc.encode().unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert_eq!(orientation(&out.bytes), Orientation::NoTransforms, "{name}");
        let read = image::load_from_memory(&out.bytes).unwrap();
        assert_eq!(read.dimensions(), (20, 50), "{name}");
    }
}

/// Review S2: an orientation SHORT outside 1–8 (0 here) is what every reader takes as none — so
/// it is 1, and patched; a tag that cannot be written in place (LONG) turns the pixels, and the
/// result says so.
#[test]
fn an_out_of_range_tag_is_patched_and_any_other_fallback_is_said() {
    let zero = jpeg_orientation_entry([0, 3, 0, 0, 0, 1, 0, 0, 0, 0]);
    assert_eq!(orientation(&zero), Orientation::NoTransforms);
    let mut doc = Doc::decode(&zero).unwrap();
    doc.turn(1).unwrap();
    let out = doc.encode().unwrap();
    assert!(out.not_kept.is_empty(), "{:?}", out.not_kept);
    assert!(changed(&zero, &out.bytes) <= 2);
    assert_eq!(orientation(&out.bytes), Orientation::Rotate90);
    let long = jpeg_orientation_entry([0, 4, 0, 0, 0, 1, 0, 0, 0, 1]);
    let mut doc = Doc::decode(&long).unwrap();
    doc.turn(1).unwrap();
    let out = doc.encode().unwrap();
    assert_eq!(orientation(&out.bytes), Orientation::NoTransforms);
    assert!(
        out.not_kept
            .iter()
            .any(|n| n.contains("could not be written as the orientation tag")),
        "{:?}",
        out.not_kept
    );
}

/// Kill and Restore with turns, a crop and a pixelize — after a clean turn back (R, L) in both
/// sessions: the next session's Restore is not refused for the R and L on the file's own
/// picture (review S5), replays every pixel, drops the rectangle drawn in the old frame, and a
/// later edit is kept after the restored ones.
#[test]
fn a_turned_crop_and_pixelize_restore_after_a_kill_pixel_for_pixel() {
    let mut fx = open("q.png", &bytes(ImageFormat::Png));
    fx.key(Key::R, Modifiers::NONE);
    fx.key(Key::L, Modifiers::NONE);
    assert!(!fx.win.doc.unsaved(), "turned back: clean");
    fx.key(Key::R, Modifiers::NONE);
    fx.win.sel.set([2, 4, 20, 40]);
    fx.drv.idle(&mut fx.win, 1);
    fx.key(Key::C, Modifiers::NONE);
    fx.win.sel.set([0, 0, 10, 10]);
    fx.drv.idle(&mut fx.win, 1);
    fx.key(Key::P, Modifiers::NONE);
    fx.blur();
    let shown = fx.win.doc.img.clone();
    assert_eq!(shown.dimensions(), (20, 40));
    // A kill, and the next open: R and L first, then Restore.
    let next = window_on(&fx.path, &fx.cache);
    drop(std::mem::replace(&mut fx.win, next));
    fx.drv = Driver::new(1000.0, 700.0);
    fx.drv.until(&mut fx.win, 10, |w| !w.rows.is_empty());
    fx.key(Key::R, Modifiers::NONE);
    fx.key(Key::L, Modifiers::NONE);
    fx.win.sel.set([0, 0, 30, 20]);
    fx.drv.idle(&mut fx.win, 2);
    fx.drv.click_text(&mut fx.win, "Restore");
    fx.drv.idle(&mut fx.win, 2);
    assert!(
        fx.win.status.text.starts_with("restored"),
        "{}",
        fx.win.status.text
    );
    assert_eq!(fx.win.doc.img, shown, "every pixel");
    assert_eq!(fx.win.rect(), None, "the old frame's rectangle went");
    assert_eq!(fx.win.doc.turned(), 1);
    fx.win.sel.set([0, 0, 4, 4]);
    fx.drv.idle(&mut fx.win, 1);
    fx.key(Key::P, Modifiers::NONE);
    fx.blur();
    let dirs = journal_dirs(&fx.cache, &fx.path);
    assert_eq!(dirs.len(), 1);
    let edits = current(&dirs[0]).edits;
    assert!(edits.ends_with("pixelize 0,0,4,4,16"), "{edits}");
    assert!(edits.contains("crop 2,4,20,40"), "{edits}");
}

/// gpt-6 must-fix (MPF): a turn alone of a multi-picture JPEG saves by its tag with the other
/// pictures kept; where that cannot be proven (its entries wrong), Save refuses and says why —
/// never the pixels, which would drop the other pictures.
#[test]
fn a_multi_picture_jpegs_turn_is_its_tag_or_refused() {
    let good = mpo(None, false);
    let mut doc = Doc::decode(&good).unwrap();
    doc.turn(1).unwrap();
    let out = doc.encode().unwrap();
    assert_eq!(orientation(&out.bytes), Orientation::Rotate90);
    assert!(out.not_kept.is_empty(), "{:?}", out.not_kept);
    let header = good.windows(4).position(|w| w == b"MPF\0").unwrap() + 4;
    let entry = header + 50 + 16 + 8;
    let mut broken = good.clone();
    let v = u32::from_be_bytes(broken[entry..entry + 4].try_into().unwrap());
    broken[entry..entry + 4].copy_from_slice(&(v + 1).to_be_bytes());
    let mut doc = Doc::decode(&broken).unwrap();
    doc.turn(1).unwrap();
    let refused = doc.encode().expect_err("refused").to_string();
    assert!(
        refused.contains("more images than the one shown"),
        "{refused}"
    );
    // A crop is today's re-encode, as before.
    doc.crop([0, 0, 10, 10]).unwrap();
    assert!(doc.encode().is_ok());
}

/// Review round 2 (gpt-6): a multi-picture JPEG whose Exif the tag cannot take (a LONG
/// orientation) and whose APP2 has fill bytes before its marker is still known to hold more
/// pictures — a turn's Save refuses, never turning the pixels; so does one whose MP entry array
/// lies outside its APP2.
#[test]
fn a_multi_picture_jpeg_the_tag_cannot_take_is_refused_not_re_encoded() {
    let mut long = b"MM\0*".to_vec();
    long.extend_from_slice(&8u32.to_be_bytes());
    long.extend_from_slice(&1u16.to_be_bytes());
    long.extend_from_slice(&[0x01, 0x12, 0, 4, 0, 0, 0, 1, 0, 0, 0, 1]);
    long.extend_from_slice(&0u32.to_be_bytes());
    for (case, layout) in [
        (
            "padded APP2, LONG orientation",
            Layout {
                exif: Some(long),
                fill: 2,
                ..Layout::default()
            },
        ),
        (
            "entry array outside the APP2",
            Layout {
                table_in_com: true,
                ..Layout::default()
            },
        ),
    ] {
        let bytes = mpo_of(layout);
        assert!(orient::multi_image(&bytes), "{case}");
        let mut doc = Doc::decode(&bytes).unwrap();
        doc.turn(1).unwrap();
        let refused = doc.encode().expect_err(case).to_string();
        assert!(
            refused.contains("more images than the one shown"),
            "{case}: {refused}"
        );
    }
}

/// Review round 2 (opus): opening a multi-picture JPEG says what a Save of any other edit does
/// not keep — its other pictures — and a turn alone, which keeps them, says nothing.
#[test]
fn a_multi_picture_jpeg_says_its_other_pictures_are_not_kept_but_by_a_turn() {
    let mut doc = Doc::decode(&mpo(None, false)).unwrap();
    let line = doc.not_kept_line().unwrap_or_default();
    assert!(line.contains("MPF"), "{line}");
    doc.turn(1).unwrap();
    assert_eq!(doc.not_kept_line(), None);
    doc.crop([0, 0, 10, 10]).unwrap();
    let out = doc.encode().unwrap();
    assert!(
        out.not_kept.iter().any(|n| n.contains("MPF")),
        "{:?}",
        out.not_kept
    );
}
