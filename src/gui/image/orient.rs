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
    /// A JPEG that holds more images than the one shown (MPF, CIPA DC-007: an Ultra HDR gain
    /// map, an MPO's second picture): where its MP directory is.
    mpf: Option<Mpf>,
}

/// An MPF APP2's MP directory: its MP header — the byte-order mark after `MPF\0`, where the
/// other images' offsets count from — and the segment's end, which bounds every part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mpf {
    header: usize,
    end: usize,
}

impl Tagged {
    /// The file holds more images than the one shown (MPF): a write that changes its length
    /// mends their entries, and a Save never turns its pixels instead (that drops them).
    pub fn multi(&self) -> bool {
        self.mpf.is_some()
    }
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
/// has none. A SHORT outside 1–8 (0, say) is what every reader takes as none: 1, written in
/// place. `None` where the block cannot take a lossless write — BigTIFF, an IFD0 past the end,
/// an orientation entry not SHORT × 1, or two of them (readers differ on which counts: never a
/// guess).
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
    let mut found = None;
    for k in 0..n {
        let entry = ifd + 2 + 12 * k;
        if u16_at(tiff, entry, big)? != ORIENTATION {
            continue;
        }
        let (kind, count) = (u16_at(tiff, entry + 2, big)?, u32_at(tiff, entry + 4, big)?);
        let value = u16_at(tiff, entry + 8, big)?;
        if found.is_some() || kind != SHORT || count != 1 {
            return None;
        }
        let value = if (1..=8).contains(&value) {
            value as u8
        } else {
            1
        };
        found = Some((value, entry + 8));
    }
    Some((found, big))
}

/// One segment of a JPEG before its image data: its marker, where it starts (its `FF`), and
/// where it ends.
struct Segment {
    marker: u8,
    start: usize,
    end: usize,
}

/// The segments of a JPEG before its image data (SOS), fill bytes (`FF` before a marker)
/// skipped — the one walk this module reads a JPEG's markers by. `None` where they do not read.
fn segments(b: &[u8]) -> Option<Vec<Segment>> {
    if b.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut out = Vec::new();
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
            // The image data (SOS) or its end.
            0xDA | 0xD9 => return Some(out),
            0x01 | 0xD0..=0xD8 => return None,
            _ => {}
        }
        let len = usize::from(u16_at(b, i + 2, true)?);
        let end = (i + 2).checked_add(len)?;
        if len < 2 || b.len() < end {
            return None;
        }
        out.push(Segment {
            marker,
            start: i,
            end,
        });
        i = end;
    }
}

/// A segment's MPF directory, if it is the MPF APP2.
fn mpf_of(b: &[u8], seg: &Segment) -> Option<Mpf> {
    (seg.marker == 0xE2 && b.get(seg.start + 4..seg.end)?.starts_with(b"MPF\0")).then_some(Mpf {
        header: seg.start + 8,
        end: seg.end,
    })
}

/// A JPEG's segments before its image data, as a write of the tag needs them.
struct Segments {
    /// The APP1 Exif segment: where it starts, and its TIFF block's range in the file.
    exif: Option<(usize, std::ops::Range<usize>)>,
    /// Where an APP1 goes when there is none: after SOI, or after JFIF's APP0 (JFIF 1.02 wants
    /// it first).
    insert: usize,
    /// The MPF APP2's directory (see [`Tagged::mpf`]).
    mpf: Option<Mpf>,
}

/// [`segments`] as a write of the tag needs them. `None` where the markers do not read, or
/// where a write could not know what readers take: two Exif APP1s (the crate reads the last,
/// others the first), two MPF APP2s.
fn jpeg_segments(b: &[u8]) -> Option<Segments> {
    let mut found = Segments {
        exif: None,
        insert: 2,
        mpf: None,
    };
    for (k, seg) in segments(b)?.iter().enumerate() {
        let data = b.get(seg.start + 4..seg.end)?;
        if seg.marker == 0xE0 && k == 0 && data.starts_with(b"JFIF\0") {
            found.insert = seg.end;
        }
        if seg.marker == 0xE1 && data.starts_with(b"Exif\0\0") {
            if found.exif.is_some() {
                return None;
            }
            found.exif = Some((seg.start, seg.start + 10..seg.end));
        }
        if let Some(mpf) = mpf_of(b, seg) {
            if found.mpf.is_some() {
                return None;
            }
            found.mpf = Some(mpf);
        }
    }
    Some(found)
}

/// The MP Index IFD's entries (CIPA DC-007 §5.2.3) of the directory `mpf`: each entry's 16
/// bytes' place in the file, and the byte order. Read inside the APP2 segment alone — the IFD
/// and the whole entry array in it, NumberOfImages (B001, LONG × 1) and MPEntry (B002,
/// UNDEFINED, 16 bytes an image) agreeing. `None` where anything does not.
fn mp_entries(b: &[u8], mpf: Mpf) -> Option<(Vec<usize>, bool)> {
    let h = b.get(mpf.header..mpf.end)?;
    let big = match h.get(..4)? {
        b"II*\0" => false,
        b"MM\0*" => true,
        _ => return None,
    };
    let ifd = u32_at(h, 4, big)?;
    let n = usize::from(u16_at(h, ifd, big)?);
    h.get(ifd..ifd.checked_add(2 + 12 * n + 4)?)?;
    let (mut images, mut table) = (None, None);
    for k in 0..n {
        let e = ifd + 2 + 12 * k;
        let (tag, kind, count) = (
            u16_at(h, e, big)?,
            u16_at(h, e + 2, big)?,
            u32_at(h, e + 4, big)?,
        );
        match tag {
            0xB001 if kind == 4 && count == 1 && images.is_none() => {
                images = Some(u32_at(h, e + 8, big)?)
            }
            0xB002 if kind == 7 && table.is_none() => table = Some((count, u32_at(h, e + 8, big)?)),
            0xB001 | 0xB002 => return None,
            _ => {}
        }
    }
    let (images, (count, at)) = (images?, table?);
    if images == 0 || count != images.checked_mul(16)? {
        return None;
    }
    h.get(at..at.checked_add(count)?)?;
    Some(((0..images).map(|i| mpf.header + at + 16 * i).collect(), big))
}

/// The length of the first JPEG in `b`, SOI to its EOI: its segments, then its entropy-coded
/// data (stuffed `FF 00` and RSTn inside it; a progressive file's next segments after it).
fn first_jpeg_len(b: &[u8]) -> Option<usize> {
    if b.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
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
            0xD9 => return Some(i + 2),
            0x01 | 0xD0..=0xD7 => {
                i += 2;
                continue;
            }
            _ => {}
        }
        let end = (i + 2).checked_add(usize::from(u16_at(b, i + 2, true)?))?;
        i = end;
        if marker == 0xDA {
            // Entropy-coded data up to the next marker: an `FF` not followed by a stuffed 00, an
            // RSTn or another fill byte.
            loop {
                let (here, next) = (*b.get(i)?, *b.get(i + 1)?);
                if here == 0xFF && !matches!(next, 0x00 | 0xD0..=0xD7 | 0xFF) {
                    break;
                }
                i += 1;
            }
        }
    }
}

/// Whether the MPF directory `mpf` says what `b` holds: the first entry is the shown image —
/// offset 0, its size the first JPEG's — and every other entry a JPEG inside the file at its
/// offset from the header; every one of them decodes.
fn mpf_holds(b: &[u8], mpf: Mpf) -> bool {
    let header = mpf.header;
    let check = || -> Option<()> {
        let (entries, big) = mp_entries(b, mpf)?;
        let first = *entries.first()?;
        let primary = first_jpeg_len(b)?;
        if u32_at(b, first + 8, big)? != 0 || u32_at(b, first + 4, big)? != primary {
            return None;
        }
        for e in entries {
            let (size, offset) = (u32_at(b, e + 4, big)?, u32_at(b, e + 8, big)?);
            let start = if offset == 0 {
                0
            } else {
                header.checked_add(offset)?
            };
            let image = b.get(start..start.checked_add(size)?)?;
            image::load_from_memory_with_format(image, ImageFormat::Jpeg).ok()?;
        }
        Some(())
    };
    check().is_some()
}

/// The MPF of `out` after a write that grew the shown image by `grown` bytes at `at` (its
/// directory now `mpf`, its header at `was` before): the shown image's size follows, and so do
/// the other images' offsets where the header stayed before the change (they moved, it did
/// not). `None` where it does not read, or a number does not fit.
fn mend_mpf(out: &mut [u8], mpf: Mpf, was: usize, at: usize, grown: usize) -> Option<()> {
    let (entries, big) = mp_entries(out, mpf)?;
    let grown = u32::try_from(grown).ok()?;
    let put = |out: &mut [u8], at: usize, v: u32| {
        let four = match big {
            true => v.to_be_bytes(),
            false => v.to_le_bytes(),
        };
        out.get_mut(at..at + 4).map(|s| s.copy_from_slice(&four))
    };
    for e in entries {
        let (size, offset) = (u32_at(out, e + 4, big)?, u32_at(out, e + 8, big)?);
        let (size, offset) = (u32::try_from(size).ok()?, u32::try_from(offset).ok()?);
        if offset == 0 {
            put(out, e + 4, size.checked_add(grown)?)?;
        } else if was < at {
            put(out, e + 8, offset.checked_add(grown)?)?;
        }
    }
    Some(())
}

/// Where `bytes` (a JPEG or a TIFF) hold their orientation, as this module can write it without
/// touching anything else; `None` for any other format or any file it cannot (the Save then
/// turns the pixels, as for any other edit).
pub fn tagged(bytes: &[u8], format: ImageFormat) -> Option<Tagged> {
    match format {
        ImageFormat::Jpeg => {
            let found = jpeg_segments(bytes)?;
            let mpf = found.mpf;
            let (value, how) = match found.exif {
                None => (1, How::Insert { at: found.insert }),
                Some((app1, tiff)) => match in_tiff(bytes.get(tiff.clone())?)? {
                    (Some((value, at)), big) => (
                        value,
                        How::Patch {
                            at: tiff.start + at,
                            big,
                        },
                    ),
                    (None, _) => (
                        1,
                        How::Append {
                            tiff: tiff.start,
                            end: tiff.end,
                            app1: Some(app1),
                        },
                    ),
                },
            };
            Some(Tagged { value, how, mpf })
        }
        ImageFormat::Tiff => {
            let (found, big) = in_tiff(bytes)?;
            let (value, how) = match found {
                Some((value, at)) => (value, How::Patch { at, big }),
                None => (
                    1,
                    How::Append {
                        tiff: 0,
                        end: bytes.len(),
                        app1: None,
                    },
                ),
            };
            Some(Tagged {
                value,
                how,
                mpf: None,
            })
        }
        _ => None,
    }
}

/// A JPEG that holds more images than the one shown (an MPF APP2 before its image data), as far
/// as its segments read.
pub fn multi_image(bytes: &[u8]) -> bool {
    // The same walk as a write's ([`segments`]), whatever its Exif holds.
    segments(bytes).is_some_and(|segs| segs.iter().any(|seg| mpf_of(bytes, seg).is_some()))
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
/// cannot be done (an APP1 past 64 KiB, a TIFF past 4 GiB) — and, for a JPEG holding more
/// images (MPF), where its MP entries do not say what the file holds before the write, or after
/// it once mended: a length-changing write moves those images.
pub fn write(bytes: &[u8], tagged: Tagged, value: u8) -> Option<Vec<u8>> {
    let mut out = written(bytes, tagged, value)?;
    let Some(mpf) = tagged.mpf else {
        return Some(out);
    };
    let grown = out.len().checked_sub(bytes.len())?;
    if grown == 0 {
        // Patched in place: nothing moved.
        return Some(out);
    }
    if !mpf_holds(bytes, mpf) {
        return None;
    }
    // Where the file grew: the inserted APP1, or the end of the grown Exif block.
    let at = match tagged.how {
        How::Insert { at } => at,
        How::Append { end, .. } => end,
        How::Patch { .. } => return None,
    };
    let shift = if mpf.header > at { grown } else { 0 };
    let now = Mpf {
        header: mpf.header + shift,
        end: mpf.end + shift,
    };
    mend_mpf(&mut out, now, mpf.header, at, grown)?;
    mpf_holds(&out, now).then_some(out)
}

/// [`write`]'s bytes, before a JPEG's MPF is mended.
fn written(bytes: &[u8], tagged: Tagged, value: u8) -> Option<Vec<u8>> {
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
