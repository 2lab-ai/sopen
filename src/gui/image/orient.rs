//! A turn written the standard way (VW-orient, owner messages 35–38; `.prd/research/orientation.md`):
//! a JPEG's or a TIFF's picture is turned by its orientation tag alone — Exif IFD0 0x0112 in a
//! JPEG's APP1, tag 274 in a TIFF's first IFD — never by its pixels, so a turn costs nothing: the
//! image data stays byte for byte, and every reader measured shows it turned. Window-free: the
//! Save's encoder ([`super::Doc::encoder`]) runs it on a worker.

use image::ImageFormat;

/// Exif's orientation tag (IFD0 0x0112, TIFF's 274): SHORT, count 1, 1–8.
const ORIENTATION: u16 = 0x0112;
const SHORT: u16 = 3;

/// The orientation `value` (1–8) turned `quarters` quarters clockwise: R on the eight Exif
/// values is 1→6→3→8→1 and 2→7→4→5→2, L the inverse (the research's table, checked against the
/// image crate's own orientations by the tests below).
pub fn turned(value: u8, quarters: u8) -> u8 {
    let r = |v: u8| match v {
        1 => 6,
        6 => 3,
        3 => 8,
        8 => 1,
        2 => 7,
        7 => 4,
        4 => 5,
        5 => 2,
        other => other,
    };
    (0..quarters % 4).fold(value, |v, _| r(v))
}

/// Where a file's orientation is, as this module writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tagged {
    /// The value the file holds now: 1 where it has none.
    pub value: u8,
    how: How,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// The two bytes at `at` (in the file), in the TIFF block's byte order.
    Patch { at: usize, big: bool },
    /// A JPEG without Exif: a minimal APP1 goes in at `at` (after SOI, or after JFIF's APP0).
    Insert { at: usize },
    /// Exif or a TIFF without the tag: a copy of IFD0 with it appended to the TIFF block, which
    /// starts at `tiff` and ends at `end` in the file; a JPEG's APP1 segment starts at `app1`.
    Append {
        tiff: usize,
        end: usize,
        app1: Option<usize>,
    },
}

fn u16_at(b: &[u8], at: usize, big: bool) -> Option<u16> {
    let s: [u8; 2] = b.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(if big {
        u16::from_be_bytes(s)
    } else {
        u16::from_le_bytes(s)
    })
}

fn u32_at(b: &[u8], at: usize, big: bool) -> Option<usize> {
    let s: [u8; 4] = b.get(at..at.checked_add(4)?)?.try_into().ok()?;
    let v = if big {
        u32::from_be_bytes(s)
    } else {
        u32::from_le_bytes(s)
    };
    usize::try_from(v).ok()
}

/// The orientation in a TIFF block (`tiff` is the whole block): its value and where, or that it
/// has none. `None` where the block cannot take a lossless write — BigTIFF, an IFD0 past the
/// end, an orientation entry not SHORT × 1 or outside 1–8 (never a second entry beside it).
fn in_tiff(tiff: &[u8]) -> Option<(Option<(u8, usize)>, bool)> {
    let big = match tiff.get(..4)? {
        b"II*\0" => false,
        b"MM\0*" => true,
        _ => return None,
    };
    let ifd = u32_at(tiff, 4, big)?;
    let n = usize::from(u16_at(tiff, ifd, big)?);
    // The whole IFD and its next-IFD offset are inside the block.
    tiff.get(ifd..ifd.checked_add(2 + 12 * n + 4)?)?;
    for k in 0..n {
        let entry = ifd + 2 + 12 * k;
        if u16_at(tiff, entry, big)? != ORIENTATION {
            continue;
        }
        let (kind, count) = (u16_at(tiff, entry + 2, big)?, u32_at(tiff, entry + 4, big)?);
        let value = u16_at(tiff, entry + 8, big)?;
        if kind != SHORT || count != 1 || !(1..=8).contains(&value) {
            return None;
        }
        return Some((Some((value as u8, entry + 8)), big));
    }
    Some((None, big))
}

/// An APP1 Exif segment: where it starts, and its TIFF block's range in the file.
type Segment = (usize, std::ops::Range<usize>);

/// The APP1 Exif segment of a JPEG, and where to put one when there is none: `(Some((segment
/// start, TIFF block range)), _)` or `(None, insert at)`. `None` where the markers before the
/// image data do not read.
fn jpeg_exif(b: &[u8]) -> Option<(Option<Segment>, usize)> {
    if b.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    // After SOI, or after JFIF's APP0 (JFIF 1.02 wants it first).
    let mut insert = 2;
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xFF {
            return None;
        }
        let marker = *b.get(i + 1)?;
        match marker {
            0xFF => {
                i += 1;
                continue;
            }
            // The image data (SOS) or its end: no Exif before it.
            0xDA | 0xD9 => return Some((None, insert)),
            0x01 | 0xD0..=0xD8 => return None,
            _ => {}
        }
        let len = usize::from(u16_at(b, i + 2, true)?);
        let data = b.get(i + 4..(i + 2).checked_add(len)?)?;
        if marker == 0xE0 && i == 2 && data.starts_with(b"JFIF\0") {
            insert = i + 2 + len;
        }
        if marker == 0xE1 && data.starts_with(b"Exif\0\0") {
            return Some((Some((i, i + 10..i + 2 + len)), insert));
        }
        i += 2 + len;
    }
}

/// Where `bytes` (a JPEG or a TIFF) hold their orientation, as this module can write it without
/// touching anything else; `None` for any other format or any file it cannot (the Save then
/// turns the pixels, as for any other edit).
pub fn tagged(bytes: &[u8], format: ImageFormat) -> Option<Tagged> {
    match format {
        ImageFormat::Jpeg => match jpeg_exif(bytes)? {
            (None, at) => Some(Tagged {
                value: 1,
                how: How::Insert { at },
            }),
            (Some((app1, tiff)), _) => {
                let (found, big) = in_tiff(&bytes[tiff.clone()])?;
                Some(match found {
                    Some((value, at)) => Tagged {
                        value,
                        how: How::Patch {
                            at: tiff.start + at,
                            big,
                        },
                    },
                    None => Tagged {
                        value: 1,
                        how: How::Append {
                            tiff: tiff.start,
                            end: tiff.end,
                            app1: Some(app1),
                        },
                    },
                })
            }
        },
        ImageFormat::Tiff => {
            let (found, big) = in_tiff(bytes)?;
            Some(match found {
                Some((value, at)) => Tagged {
                    value,
                    how: How::Patch { at, big },
                },
                None => Tagged {
                    value: 1,
                    how: How::Append {
                        tiff: 0,
                        end: bytes.len(),
                        app1: None,
                    },
                },
            })
        }
        _ => None,
    }
}

/// A big-endian TIFF block whose IFD0 holds only the orientation `value`.
fn minimal_tiff(value: u8) -> Vec<u8> {
    let mut t = b"MM\0*".to_vec();
    t.extend_from_slice(&8u32.to_be_bytes());
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&ORIENTATION.to_be_bytes());
    t.extend_from_slice(&SHORT.to_be_bytes());
    t.extend_from_slice(&1u32.to_be_bytes());
    t.extend_from_slice(&u16::from(value).to_be_bytes());
    t.extend_from_slice(&[0, 0]);
    t.extend_from_slice(&0u32.to_be_bytes());
    t
}

/// The TIFF block `tiff` with a copy of its IFD0 appended (word-aligned), the orientation entry
/// added in tag order, and the header pointing at the copy: every offset in the block stays
/// valid, as nothing before the end moves.
fn appended(tiff: &[u8], value: u8) -> Option<Vec<u8>> {
    let big = tiff.starts_with(b"MM");
    let ifd = u32_at(tiff, 4, big)?;
    let n = usize::from(u16_at(tiff, ifd, big)?);
    let mut entries: Vec<&[u8]> = (0..n)
        .map(|k| tiff.get(ifd + 2 + 12 * k..ifd + 14 + 12 * k))
        .collect::<Option<_>>()?;
    let next = tiff.get(ifd + 2 + 12 * n..ifd + 6 + 12 * n)?;
    let mut entry = Vec::with_capacity(12);
    let word = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let long = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    entry.extend_from_slice(&word(ORIENTATION));
    entry.extend_from_slice(&word(SHORT));
    entry.extend_from_slice(&long(1));
    entry.extend_from_slice(&word(u16::from(value)));
    entry.extend_from_slice(&[0, 0]);
    entries.push(&entry);
    entries.sort_by_key(|e| u16_at(e, 0, big).unwrap_or(u16::MAX));
    let mut out = tiff.to_vec();
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let at = u32::try_from(out.len()).ok()?;
    out.extend_from_slice(&word(u16::try_from(n + 1).ok()?));
    for e in entries {
        out.extend_from_slice(e);
    }
    out.extend_from_slice(next);
    out[4..8].copy_from_slice(&long(at));
    Some(out)
}

/// `bytes` with their orientation set to `value` (1–8) as `tagged` found it, nothing else
/// changed: the two bytes patched, a minimal APP1 inserted, or IFD0 appended. `None` where that
/// cannot be done (an APP1 past 64 KiB, a TIFF past 4 GiB).
pub fn write(bytes: &[u8], tagged: Tagged, value: u8) -> Option<Vec<u8>> {
    match tagged.how {
        How::Patch { at, big } => {
            let mut out = bytes.to_vec();
            let two = match big {
                true => u16::from(value).to_be_bytes(),
                false => u16::from(value).to_le_bytes(),
            };
            out.get_mut(at..at + 2)?.copy_from_slice(&two);
            Some(out)
        }
        How::Insert { at } => {
            let mut payload = b"Exif\0\0".to_vec();
            payload.extend_from_slice(&minimal_tiff(value));
            let mut out = Vec::with_capacity(bytes.len() + payload.len() + 4);
            out.extend_from_slice(bytes.get(..at)?);
            out.extend_from_slice(&[0xFF, 0xE1]);
            out.extend_from_slice(&u16::try_from(payload.len() + 2).ok()?.to_be_bytes());
            out.extend_from_slice(&payload);
            out.extend_from_slice(bytes.get(at..)?);
            Some(out)
        }
        How::Append { tiff, end, app1 } => {
            let block = appended(bytes.get(tiff..end)?, value)?;
            let mut out = Vec::with_capacity(bytes.len() + block.len() - (end - tiff));
            match app1 {
                Some(app1) => {
                    // The segment's length: its two bytes, `Exif\0\0` and the block.
                    let len = u16::try_from(2 + 6 + block.len()).ok()?;
                    out.extend_from_slice(bytes.get(..app1 + 2)?);
                    out.extend_from_slice(&len.to_be_bytes());
                    out.extend_from_slice(bytes.get(app1 + 4..tiff)?);
                }
                None => {
                    // A whole TIFF file: its offsets are 32-bit.
                    u32::try_from(block.len()).ok()?;
                    out.extend_from_slice(bytes.get(..tiff)?);
                }
            }
            out.extend_from_slice(&block);
            out.extend_from_slice(bytes.get(end..)?);
            Some(out)
        }
    }
}

#[cfg(test)]
#[path = "orient_tests.rs"]
pub(super) mod tests;
