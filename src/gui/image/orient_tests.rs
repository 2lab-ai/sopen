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

/// The orientation the image crate reads in `bytes` (for the window's tests).
pub(in crate::gui::image) fn orientation_of_bytes(bytes: &[u8]) -> Orientation {
    orientation(bytes)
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
    // The appended IFD0's tags in ascending order (TIFF 6.0 p.15), the orientation among them.
    let tags = |t: &[u8]| {
        let ifd = u32::from_be_bytes(t[4..8].try_into().unwrap()) as usize;
        let n = u16::from_be_bytes([t[ifd], t[ifd + 1]]) as usize;
        (0..n)
            .map(|k| u16::from_be_bytes([t[ifd + 2 + 12 * k], t[ifd + 3 + 12 * k]]))
            .collect::<Vec<u16>>()
    };
    assert_eq!(tags(&old), [0x010E, 0x8769]);
    assert_eq!(tags(&new), [0x010E, 0x0112, 0x8769]);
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
        // Nothing before the end moves but the header's pointer to IFD0.
        assert_eq!(&appended[..4], &plain[..4]);
        assert_eq!(appended[8..plain.len()], plain[8..], "{little}");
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

/// A 16×8 picture of its own, the `k`th: a "gain map" or another image an MPF names.
fn picture(k: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(16, 8, |x, y| {
        image::Rgb([x as u8 * 15, y as u8 * 30, 40 * k])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .write_image(img.as_raw(), 16, 8, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

/// How a multi-picture fixture is laid out ([`mpo_of`]).
#[derive(Clone, Default)]
pub(in crate::gui::image) struct Layout {
    /// The APP1 Exif's TIFF block, if any.
    pub exif: Option<Vec<u8>>,
    /// The MPF APP2 before the APP1 (else after it).
    pub app2_first: bool,
    /// The MP directory little-endian (else big-endian).
    pub little: bool,
    /// Pictures after the shown one (at least 1).
    pub more: u8,
    /// The MP entry array in a COM segment after the APP2, outside it (refused).
    pub table_in_com: bool,
    /// Fill bytes (`FF`) before the APP2's marker.
    pub fill: usize,
}

/// A multi-picture JPEG (MPF, CIPA DC-007; an Ultra HDR file's layout): the fixture with JFIF's
/// APP0, the layout's APP1 and an MPF APP2 whose entries name the shown image (offset 0, its
/// size) and the [`picture`]s appended after its EOI (offsets from the MP header).
pub(in crate::gui::image) fn mpo_of(layout: Layout) -> Vec<u8> {
    let n = 1 + usize::from(layout.more.max(1));
    let little = layout.little;
    let long = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let word = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let primary = jpeg(None);
    let app0_end = 4 + u16::from_be_bytes([primary[4], primary[5]]) as usize;
    let app1 = layout.exif.map(|t| {
        let mut seg = vec![0xFF, 0xE1];
        seg.extend_from_slice(&((t.len() + 8) as u16).to_be_bytes());
        seg.extend_from_slice(b"Exif\0\0");
        seg.extend_from_slice(&t);
        seg
    });
    // MP header: byte order, the IFD at 8 with three entries, the entry array after it (or in
    // the COM after the APP2: past the header's 50 bytes, the APP2's end, the COM's 4).
    let table = 16 * n as u32;
    let at = if layout.table_in_com { 50 + 4 } else { 50 };
    let mut h = if layout.little {
        b"II*\0".to_vec()
    } else {
        b"MM\0*".to_vec()
    };
    h.extend_from_slice(&long(8));
    h.extend_from_slice(&word(3));
    for (tag, kind, count, value) in [
        (0xB000u16, 7u16, 4u32, u32::from_be_bytes(*b"0100")),
        (0xB001, 4, 1, n as u32),
        (0xB002, 7, table, at),
    ] {
        h.extend_from_slice(&word(tag));
        h.extend_from_slice(&word(kind));
        h.extend_from_slice(&long(count));
        match tag {
            0xB000 => h.extend_from_slice(b"0100"),
            _ => h.extend_from_slice(&long(value)),
        }
    }
    h.extend_from_slice(&long(0));
    let mut com = Vec::new();
    match layout.table_in_com {
        true => {
            com.extend_from_slice(&[0xFF, 0xFE]);
            com.extend_from_slice(&((table + 2) as u16).to_be_bytes());
            com.extend(std::iter::repeat_n(0, table as usize));
        }
        false => h.extend(std::iter::repeat_n(0, table as usize)),
    }
    let mut app2 = vec![0xFF; layout.fill];
    app2.extend_from_slice(&[0xFF, 0xE2]);
    app2.extend_from_slice(&((h.len() + 6) as u16).to_be_bytes());
    app2.extend_from_slice(b"MPF\0");
    app2.extend_from_slice(&h);
    app2.extend_from_slice(&com);
    let mut out = primary[..app0_end].to_vec();
    let segments = match (app1, layout.app2_first) {
        (Some(app1), false) => [app1, app2].concat(),
        (Some(app1), true) => [app2, app1].concat(),
        (None, _) => app2,
    };
    out.extend_from_slice(&segments);
    out.extend_from_slice(&primary[app0_end..]);
    let header = out.windows(4).position(|w| w == b"MPF\0").unwrap() + 4;
    let more: Vec<Vec<u8>> = (1..n as u8).map(picture).collect();
    let mut start = out.len();
    let mut entries = vec![(0x0003_0000u32, out.len(), 0usize)];
    for p in &more {
        entries.push((0, p.len(), start - header));
        start += p.len();
    }
    for (i, (attr, size, offset)) in entries.into_iter().enumerate() {
        let e = header + at as usize + 16 * i;
        out[e..e + 4].copy_from_slice(&long(attr));
        out[e + 4..e + 8].copy_from_slice(&long(size as u32));
        out[e + 8..e + 12].copy_from_slice(&long(offset as u32));
    }
    for p in more {
        out.extend_from_slice(&p);
    }
    out
}

/// [`mpo_of`] big-endian, two pictures, the array in the APP2.
pub(in crate::gui::image) fn mpo(exif: Option<Vec<u8>>, app2_first: bool) -> Vec<u8> {
    let out = mpo_of(Layout {
        exif,
        app2_first,
        ..Layout::default()
    });
    let mpf = jpeg_segments(&out).unwrap().mpf.unwrap();
    assert!(mpf_holds(&out, mpf), "the fixture's MPF says what it holds");
    out
}

/// What an MPF names, read with the image crate: each entry's picture.
pub(in crate::gui::image) fn mp_pictures(b: &[u8]) -> Vec<image::RgbaImage> {
    let mpf = jpeg_segments(b).unwrap().mpf.unwrap();
    let (entries, big) = mp_entries(b, mpf).unwrap();
    entries
        .iter()
        .map(|&e| {
            let size = u32_at(b, e + 4, big).unwrap();
            let start = match u32_at(b, e + 8, big).unwrap() {
                0 => 0,
                offset => mpf.header + offset,
            };
            image::load_from_memory(&b[start..start + size])
                .unwrap()
                .to_rgba8()
        })
        .collect()
}

/// gpt-6 must-fix (MPF): a multi-picture JPEG's turn by its tag keeps its other pictures — the
/// entries mended where the write changes the file's length (the shown image's size; the second
/// image's offset where the MP header stays before the change), untouched by a patch in place.
#[test]
fn a_multi_picture_jpegs_tag_write_keeps_its_other_pictures() {
    let without = exif_block(&[(0x010E, 2, 4, u32::from_be_bytes(*b"hi!\0"))]);
    let cases = [
        (
            "no Exif: APP1 inserted before the APP2",
            mpo(None, false),
            false,
        ),
        (
            "Exif before the APP2: grown",
            mpo(Some(without.clone()), false),
            false,
        ),
        (
            "APP2 before the Exif: grown after the header",
            mpo(Some(without), true),
            false,
        ),
        (
            "Exif with the tag: patched",
            mpo(Some(exif_block(&[(0x0112, 3, 1, 1)])), false),
            true,
        ),
    ];
    for (case, before, patched) in cases {
        let pictures = mp_pictures(&before);
        let at = tagged(&before, ImageFormat::Jpeg).unwrap();
        assert!(at.multi(), "{case}");
        let after = write(&before, at, 6).unwrap_or_else(|| panic!("{case}: refused"));
        assert_eq!(orientation(&after), Orientation::Rotate90, "{case}");
        if patched {
            assert_eq!(changed(&before, &after), 1, "{case}");
        }
        // Every picture the MPF names reads as before; the second is the same bytes.
        assert_eq!(mp_pictures(&after), pictures, "{case}");
        assert!(after.ends_with(&picture(1)), "{case}");
    }
    // Little-endian, three pictures and more, fill bytes before the APP2: the same.
    let without = exif_block(&[(0x010E, 2, 4, u32::from_be_bytes(*b"hi!\0"))]);
    for (case, layout) in [
        (
            "little-endian, inserted",
            Layout {
                little: true,
                ..Layout::default()
            },
        ),
        (
            "little-endian, APP2 before the grown Exif",
            Layout {
                little: true,
                app2_first: true,
                exif: Some(without.clone()),
                ..Layout::default()
            },
        ),
        (
            "four pictures, inserted",
            Layout {
                more: 3,
                ..Layout::default()
            },
        ),
        (
            "three pictures, APP2 before the grown Exif",
            Layout {
                more: 2,
                app2_first: true,
                exif: Some(without.clone()),
                ..Layout::default()
            },
        ),
        (
            "fill bytes before the APP2",
            Layout {
                fill: 3,
                ..Layout::default()
            },
        ),
    ] {
        let before = mpo_of(layout);
        let pictures = mp_pictures(&before);
        let at = tagged(&before, ImageFormat::Jpeg).unwrap();
        assert!(at.multi(), "{case}");
        let after = write(&before, at, 6).unwrap_or_else(|| panic!("{case}: refused"));
        assert_eq!(orientation(&after), Orientation::Rotate90, "{case}");
        assert_eq!(mp_pictures(&after), pictures, "{case}");
    }
}

/// An MPF that does not say what the file holds (the second image's offset off by one) takes no
/// length-changing write — refused, never guessed; nor does a file with two MPF APP2s.
#[test]
fn a_multi_picture_jpeg_whose_entries_are_wrong_is_refused() {
    let mut broken = mpo(None, false);
    let header = broken.windows(4).position(|w| w == b"MPF\0").unwrap() + 4;
    let offset = header + 50 + 16 + 8;
    let v = u32::from_be_bytes(broken[offset..offset + 4].try_into().unwrap());
    broken[offset..offset + 4].copy_from_slice(&(v + 1).to_be_bytes());
    let at = tagged(&broken, ImageFormat::Jpeg).unwrap();
    assert!(at.multi());
    assert_eq!(write(&broken, at, 6), None);
    // Round 2: the entry array outside the APP2 (in a COM after it) — refused, never mended.
    let outside = mpo_of(Layout {
        table_in_com: true,
        ..Layout::default()
    });
    let at = tagged(&outside, ImageFormat::Jpeg).unwrap();
    assert!(at.multi());
    assert_eq!(write(&outside, at, 6), None, "the table outside the APP2");
    // NumberOfImages (B001) disagreeing with the entry array's length: refused.
    let mut disagree = mpo(None, false);
    let header = disagree.windows(4).position(|w| w == b"MPF\0").unwrap() + 4;
    let images = header + 8 + 2 + 12 + 8;
    assert_eq!(disagree[images..images + 4], 2u32.to_be_bytes());
    disagree[images..images + 4].copy_from_slice(&3u32.to_be_bytes());
    let at = tagged(&disagree, ImageFormat::Jpeg).unwrap();
    assert_eq!(
        write(&disagree, at, 6),
        None,
        "B001 says 3, the array holds 2"
    );
    // Two MPF APP2s: not read at all.
    let good = mpo(None, false);
    let app2 = good.windows(4).position(|w| w == b"MPF\0").unwrap() - 4;
    let len = 2 + u16::from_be_bytes([good[app2 + 2], good[app2 + 3]]) as usize;
    let twice = [&good[..app2 + len], &good[app2..]].concat();
    assert_eq!(tagged(&twice, ImageFormat::Jpeg), None);
    assert!(multi_image(&twice));
}

/// gpt-6 nice-to-have: hostile files, table-driven — each refused (`None`), or written so that
/// the crate reads the turn meant; never a panic.
#[test]
fn hostile_files_are_refused_or_written_as_meant() {
    let entry = |tag: u16, kind: u16, count: u32, value: u32| (tag, kind, count, value);
    // A TIFF block of these IFD0 entries (values inline), its header's IFD0 offset `ifd0`,
    // its next-IFD pointer `next`; `n` the count it claims.
    let block = |entries: &[(u16, u16, u32, u32)], n: u16, ifd0: u32, next: u32| {
        let mut t = b"MM\0*".to_vec();
        t.extend_from_slice(&ifd0.to_be_bytes());
        t.extend_from_slice(&n.to_be_bytes());
        for &(tag, kind, count, value) in entries {
            t.extend_from_slice(&tag.to_be_bytes());
            t.extend_from_slice(&kind.to_be_bytes());
            t.extend_from_slice(&count.to_be_bytes());
            match kind {
                3 => {
                    t.extend_from_slice(&(value as u16).to_be_bytes());
                    t.extend_from_slice(&[0, 0]);
                }
                _ => t.extend_from_slice(&value.to_be_bytes()),
            }
        }
        t.extend_from_slice(&next.to_be_bytes());
        t
    };
    let orient = entry(0x0112, 3, 1, 1);
    let desc = entry(0x010E, 2, 4, u32::from_be_bytes(*b"hi!\0"));
    let xmp = {
        let mut b = jpeg(None);
        let payload = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>";
        let mut seg = vec![0xFF, 0xE1];
        seg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        seg.extend_from_slice(payload);
        let at = 4 + u16::from_be_bytes([b[4], b[5]]) as usize;
        b.splice(at..at, seg);
        b
    };
    let two_exif = {
        let one = jpeg(Some(block(&[orient], 1, 8, 0)));
        let at = 4 + u16::from_be_bytes([one[4], one[5]]) as usize;
        let len = 2 + u16::from_be_bytes([one[at + 2], one[at + 3]]) as usize;
        [&one[..at + len], &one[at..]].concat()
    };
    let truncated = {
        let mut b = jpeg(Some(block(&[desc], 1, 8, 0)));
        b.truncate(30);
        b
    };
    let cases: Vec<(&str, Vec<u8>, Option<Orientation>)> = vec![
        (
            "entries fewer than the count says",
            jpeg(Some(block(&[orient], 9, 8, 0))),
            None,
        ),
        (
            "IFD0 past the block",
            jpeg(Some(block(&[orient], 1, 0xFFFF_FFF0, 0))),
            None,
        ),
        (
            "orientation count 2",
            jpeg(Some(block(&[entry(0x0112, 3, 2, 6)], 1, 8, 0))),
            None,
        ),
        (
            "two orientation entries",
            jpeg(Some(block(&[orient, entry(0x0112, 3, 1, 3)], 2, 8, 0))),
            None,
        ),
        (
            "next IFD pointing at itself",
            jpeg(Some(block(&[desc], 1, 8, 8))),
            Some(Orientation::Rotate90),
        ),
        ("two Exif APP1s", two_exif, None),
        ("XMP only", xmp, Some(Orientation::Rotate90)),
        ("cut short in its segments", truncated, None),
        ("SOI alone", vec![0xFF, 0xD8], None),
        ("nothing", Vec::new(), None),
        (
            "a segment of length 0",
            vec![0xFF, 0xD8, 0xFF, 0xE1, 0, 0, 0xFF, 0xD9],
            None,
        ),
    ];
    for (case, bytes, meant) in cases {
        let wrote = tagged(&bytes, ImageFormat::Jpeg).and_then(|at| write(&bytes, at, 6));
        assert_eq!(wrote.as_deref().map(orientation), meant, "{case}");
    }
    // TIFF: the same block as a whole file (its strips do not matter to the tag).
    for (case, bytes) in [
        (
            "TIFF entries fewer than the count says",
            block(&[orient], 9, 8, 0),
        ),
        (
            "TIFF IFD0 past the end",
            block(&[orient], 1, 0xFFFF_FFF0, 0),
        ),
        (
            "TIFF duplicate orientation",
            block(&[orient, orient], 2, 8, 0),
        ),
    ] {
        assert_eq!(tagged(&bytes, ImageFormat::Tiff), None, "{case}");
    }
}
