//! The orientation tag written losslessly (research E): the table of turns against the image
//! crate's own orientations, and each way a JPEG or a TIFF takes the tag — patched in place, a
//! minimal APP1 inserted, IFD0 appended — read back by the crate, the rest of the file untouched.

use super::*;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Rgba, RgbaImage};
use std::io::Cursor;

/// The research's 64×32 fixture: four quadrants of their own colour — top-left blue, top-right
/// red, bottom-left green, bottom-right white — so every turn and flip shows.
pub(in crate::gui::image) fn quadrants() -> RgbaImage {
    RgbaImage::from_fn(64, 32, |x, y| match (x < 32, y < 16) {
        (true, true) => Rgba([0, 0, 255, 255]),
        (false, true) => Rgba([255, 0, 0, 255]),
        (true, false) => Rgba([0, 255, 0, 255]),
        (false, false) => Rgba([255, 255, 255, 255]),
    })
}

/// The picture turned `quarters` quarters clockwise.
fn cw(img: &DynamicImage, quarters: u8) -> DynamicImage {
    (0..quarters).fold(img.clone(), |i, _| i.rotate90())
}

fn orientation(bytes: &[u8]) -> Orientation {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .into_decoder()
        .unwrap();
    decoder.orientation().unwrap()
}

/// A big-endian TIFF block: IFD0 of `ifd0` entries (each `(tag, type, count, inline value)`),
/// then an Exif IFD holding DateTimeOriginal — its text after it — pointed at from IFD0.
fn exif_block(ifd0: &[(u16, u16, u32, u32)]) -> Vec<u8> {
    let date = b"2026:12:01 12:34:56\0";
    let mut entries: Vec<(u16, u16, u32, u32)> = ifd0.to_vec();
    entries.push((0x8769, 4, 1, 0));
    entries.sort_by_key(|e| e.0);
    let exif_at = 8 + 2 + 12 * entries.len() as u32 + 4;
    let date_at = exif_at + 2 + 12 + 4;
    let mut t = b"MM\0*".to_vec();
    t.extend_from_slice(&8u32.to_be_bytes());
    t.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    for (tag, kind, count, value) in entries {
        t.extend_from_slice(&tag.to_be_bytes());
        t.extend_from_slice(&kind.to_be_bytes());
        t.extend_from_slice(&count.to_be_bytes());
        let value = if tag == 0x8769 { exif_at } else { value };
        match kind {
            3 => {
                t.extend_from_slice(&(value as u16).to_be_bytes());
                t.extend_from_slice(&[0, 0]);
            }
            _ => t.extend_from_slice(&value.to_be_bytes()),
        }
    }
    t.extend_from_slice(&0u32.to_be_bytes());
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&0x9003u16.to_be_bytes());
    t.extend_from_slice(&2u16.to_be_bytes());
    t.extend_from_slice(&(date.len() as u32).to_be_bytes());
    t.extend_from_slice(&date_at.to_be_bytes());
    t.extend_from_slice(&0u32.to_be_bytes());
    t.extend_from_slice(date);
    t
}

/// The fixture as a JPEG (the crate's encoder: JFIF's APP0 first), with `exif` as its APP1.
fn jpeg(exif: Option<Vec<u8>>) -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(quadrants()).to_rgb8();
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95);
    if let Some(exif) = exif {
        enc.set_exif_metadata(exif).unwrap();
    }
    enc.write_image(img.as_raw(), 64, 32, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn tiff(little: bool, with_tag: Option<u16>) -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(quadrants()).to_rgb8();
    let mut cursor = Cursor::new(Vec::new());
    image::codecs::tiff::TiffEncoder::new(&mut cursor)
        .write_image(img.as_raw(), 64, 32, image::ExtendedColorType::Rgb8)
        .unwrap();
    let mut bytes = cursor.into_inner();
    assert!(
        bytes.starts_with(b"II"),
        "the crate writes little-endian TIFF"
    );
    if !little {
        bytes = big_endian(&bytes);
    }
    if let Some(value) = with_tag {
        let at = tagged(&bytes, ImageFormat::Tiff).unwrap();
        bytes = write(&bytes, at, value as u8).unwrap();
    }
    bytes
}

/// A little-endian baseline TIFF as big-endian: header, IFD0's entries and the strip it points
/// at stay where they are; the 8-bit samples need no swap.
fn big_endian(le: &[u8]) -> Vec<u8> {
    let u16le = |at: usize| u16::from_le_bytes([le[at], le[at + 1]]);
    let u32le = |at: usize| u32::from_le_bytes(le[at..at + 4].try_into().unwrap());
    let mut be = le.to_vec();
    be[..4].copy_from_slice(b"MM\0*");
    be[4..8].copy_from_slice(&u32le(4).to_be_bytes());
    let ifd = u32le(4) as usize;
    let n = u16le(ifd) as usize;
    be[ifd..ifd + 2].copy_from_slice(&(n as u16).to_be_bytes());
    for k in 0..n {
        let e = ifd + 2 + 12 * k;
        let (kind, count) = (u16le(e + 2), u32le(e + 4));
        be[e..e + 2].copy_from_slice(&u16le(e).to_be_bytes());
        be[e + 2..e + 4].copy_from_slice(&kind.to_be_bytes());
        be[e + 4..e + 8].copy_from_slice(&count.to_be_bytes());
        let size = match kind {
            3 => 2,
            4 => 4,
            5 => 8,
            _ => 1,
        } * count as usize;
        if size <= 4 && kind == 3 {
            for i in 0..count as usize {
                be[e + 8 + 2 * i..e + 10 + 2 * i]
                    .copy_from_slice(&u16le(e + 8 + 2 * i).to_be_bytes());
            }
        } else if size <= 4 && kind == 4 {
            be[e + 8..e + 12].copy_from_slice(&u32le(e + 8).to_be_bytes());
        } else if size > 4 {
            let at = u32le(e + 8);
            be[e + 8..e + 12].copy_from_slice(&at.to_be_bytes());
            let at = at as usize;
            for i in 0..count as usize {
                match kind {
                    3 => be[at + 2 * i..at + 2 * i + 2]
                        .copy_from_slice(&u16le(at + 2 * i).to_be_bytes()),
                    4 => be[at + 4 * i..at + 4 * i + 4]
                        .copy_from_slice(&u32le(at + 4 * i).to_be_bytes()),
                    5 => {
                        for j in 0..2 {
                            let o = at + 8 * i + 4 * j;
                            be[o..o + 4].copy_from_slice(&u32le(o).to_be_bytes());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let next = ifd + 2 + 12 * n;
    be[next..next + 4].copy_from_slice(&u32le(next).to_be_bytes());
    be
}

fn changed(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

/// Where the image data starts (SOS).
fn sos(b: &[u8]) -> usize {
    (2..b.len() - 1)
        .find(|&i| b[i] == 0xFF && b[i + 1] == 0xDA)
        .unwrap()
}

/// R and L on all eight values, against the crate: the picture a value shows, turned, is the
/// one the turned value shows — and the research's table, literally.
#[test]
fn r_and_l_on_the_eight_values_turn_what_each_shows() {
    let stored = DynamicImage::ImageRgba8(quadrants());
    let shown = |value: u8| {
        let mut img = stored.clone();
        img.apply_orientation(Orientation::from_exif(value).unwrap());
        img
    };
    for value in 1..=8 {
        for quarters in 1..=3 {
            assert_eq!(
                cw(&shown(value), quarters),
                shown(turned(value, quarters)),
                "{value} turned {quarters}"
            );
        }
        assert_eq!(turned(value, 0), value);
        assert_eq!(turned(turned(value, 1), 3), value, "R then L");
    }
    let r: Vec<u8> = [1, 6, 3, 8, 2, 7, 4, 5].map(|v| turned(v, 1)).to_vec();
    assert_eq!(r, [6, 3, 8, 1, 7, 4, 5, 2]);
    let l: Vec<u8> = [1, 8, 3, 6, 2, 5, 4, 7].map(|v| turned(v, 3)).to_vec();
    assert_eq!(l, [8, 3, 6, 1, 5, 4, 7, 2]);
}

/// Exif with the tag: two bytes at most change, the length and the image data do not.
#[test]
fn a_jpeg_with_the_tag_has_its_two_bytes_patched() {
    let before = jpeg(Some(exif_block(&[(0x0112, 3, 1, 1)])));
    assert_eq!(orientation(&before), Orientation::NoTransforms);
    let at = tagged(&before, ImageFormat::Jpeg).unwrap();
    assert_eq!(at.value, 1);
    let after = write(&before, at, turned(at.value, 1)).unwrap();
    assert_eq!(orientation(&after), Orientation::Rotate90);
    assert!(
        changed(&before, &after) <= 2,
        "{}",
        changed(&before, &after)
    );
    // Both byte orders.
    let le: Vec<u8> = {
        let mut t = b"II*\0".to_vec();
        t.extend_from_slice(&8u32.to_le_bytes());
        t.extend_from_slice(&1u16.to_le_bytes());
        t.extend_from_slice(&0x0112u16.to_le_bytes());
        t.extend_from_slice(&3u16.to_le_bytes());
        t.extend_from_slice(&1u32.to_le_bytes());
        t.extend_from_slice(&[8, 0, 0, 0]);
        t.extend_from_slice(&0u32.to_le_bytes());
        t
    };
    let before = jpeg(Some(le));
    let at = tagged(&before, ImageFormat::Jpeg).unwrap();
    assert_eq!(at.value, 8);
    let after = write(&before, at, turned(8, 1)).unwrap();
    assert_eq!(orientation(&after), Orientation::NoTransforms);
    assert_eq!(changed(&before, &after), 1);
}

/// No Exif: a minimal APP1 after JFIF's APP0; from SOS on, the bytes are the same.
#[test]
fn a_jpeg_without_exif_gets_a_minimal_app1_after_jfif() {
    let before = jpeg(None);
    assert!(before[2..4] == [0xFF, 0xE0], "the crate writes JFIF's APP0");
    let at = tagged(&before, ImageFormat::Jpeg).unwrap();
    assert_eq!(at.value, 1);
    let after = write(&before, at, 6).unwrap();
    assert_eq!(orientation(&after), Orientation::Rotate90);
    assert_eq!(&after[sos(&after)..], &before[sos(&before)..]);
    assert_eq!(after[2..4], [0xFF, 0xE0], "JFIF's APP0 stays first");
    assert_eq!(after.len(), before.len() + 2 + 34);
    // Written again, it is patched in place.
    let again = tagged(&after, ImageFormat::Jpeg).unwrap();
    assert_eq!(again.value, 6);
    let back = write(&after, again, 1).unwrap();
    assert_eq!(orientation(&back), Orientation::NoTransforms);
    assert_eq!(changed(&after, &back), 1);
}

/// Exif without the tag: IFD0 appended with it, the Exif IFD (DateTimeOriginal) kept where it
/// was and still pointed at; the image data the same.
#[test]
fn a_jpeg_whose_exif_lacks_the_tag_gets_ifd0_appended() {
    let before = jpeg(Some(exif_block(&[(
        0x010E,
        2,
        4,
        u32::from_be_bytes(*b"hi!\0"),
    )])));
    let at = tagged(&before, ImageFormat::Jpeg).unwrap();
    assert_eq!(at.value, 1);
    let after = write(&before, at, 8).unwrap();
    assert_eq!(orientation(&after), Orientation::Rotate270);
    assert_eq!(&after[sos(&after)..], &before[sos(&before)..]);
    let date = b"2026:12:01 12:34:56";
    let find = |b: &[u8]| b.windows(date.len()).position(|w| w == date);
    assert_eq!(
        find(&after),
        find(&before),
        "DateTimeOriginal stays where it was"
    );
    // The new IFD0 points at the same Exif IFD.
    let decoder = |b: &[u8]| {
        let mut d = ImageReader::new(Cursor::new(b.to_vec()))
            .with_guessed_format()
            .unwrap()
            .into_decoder()
            .unwrap();
        d.exif_metadata().unwrap().unwrap()
    };
    let (old, new) = (decoder(&before), decoder(&after));
    let pointer = |t: &[u8]| {
        let ifd = u32::from_be_bytes(t[4..8].try_into().unwrap()) as usize;
        let n = u16::from_be_bytes([t[ifd], t[ifd + 1]]) as usize;
        (0..n)
            .map(|k| &t[ifd + 2 + 12 * k..ifd + 14 + 12 * k])
            .find(|e| e[..2] == [0x87, 0x69])
            .map(|e| e[8..12].to_vec())
    };
    assert_eq!(pointer(&new), pointer(&old));
    assert!(pointer(&new).is_some());
    // Tags in ascending order (TIFF 6.0 p.15).
    assert_eq!(tagged(&after, ImageFormat::Jpeg).unwrap().value, 8);
}

/// A TIFF, little- and big-endian: patched where it has the tag, IFD0 appended where not; the
/// pixels decode the same.
#[test]
fn a_tiff_takes_tag_274_patched_or_appended() {
    for little in [true, false] {
        let plain = tiff(little, None);
        assert_eq!(orientation(&plain), Orientation::NoTransforms, "{little}");
        let at = tagged(&plain, ImageFormat::Tiff).unwrap();
        let appended = write(&plain, at, 6).unwrap();
        assert_eq!(orientation(&appended), Orientation::Rotate90, "{little}");
        assert_eq!(&appended[..8][..2], &plain[..2]);
        let pixels = |b: &[u8]| image::load_from_memory(b).unwrap().to_rgba8();
        assert_eq!(pixels(&appended), pixels(&plain), "{little}");
        let at = tagged(&appended, ImageFormat::Tiff).unwrap();
        assert_eq!(at.value, 6);
        let patched = write(&appended, at, 3).unwrap();
        assert_eq!(orientation(&patched), Orientation::Rotate180, "{little}");
        assert_eq!(changed(&appended, &patched), 1, "{little}");
    }
}

/// What cannot be written without loss is left to the pixels: an orientation entry not SHORT,
/// BigTIFF, another format; an APP1 that would pass 64 KiB.
#[test]
fn what_cannot_take_the_tag_losslessly_says_so() {
    let long = jpeg(Some(exif_block(&[(0x0112, 4, 1, 6)])));
    assert_eq!(tagged(&long, ImageFormat::Jpeg), None);
    let mut big = b"II+\0".to_vec();
    big.extend_from_slice(&[8, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(tagged(&big, ImageFormat::Tiff), None);
    assert_eq!(tagged(&jpeg(None), ImageFormat::Png), None);
    // An Exif block that already fills the segment: one more IFD0 does not fit.
    let mut full = exif_block(&[]);
    full.resize(65535 - 8 - 4, 0);
    let bytes = jpeg(Some(full));
    let at = tagged(&bytes, ImageFormat::Jpeg).unwrap();
    assert_eq!(write(&bytes, at, 6), None);
}
