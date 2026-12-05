use super::*;
use std::io::Cursor;

const ONE: i32 = 0x1_0000;
const W: i32 = 0x4000_0000;
const IDENTITY: [i32; 9] = [ONE, 0, 0, 0, ONE, 0, 0, 0, W];

/// A box: its 32-bit size, its type, its payload.
fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

/// A box with a 64-bit size (`size` 1, then the large size).
fn boxed64(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = 1u32.to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(&((payload.len() + 16) as u64).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// A `tkhd` of `version` 0 or 1 for track `id` with `matrix`, and where its matrix starts
/// within the box.
fn tkhd(version: u8, id: u32, matrix: [i32; 9]) -> (Vec<u8>, usize) {
    let mut p = vec![version, 0, 0, 7];
    let time = if version == 1 { 8 } else { 4 };
    p.extend(vec![0xAA; 2 * time]); // creation, modification
    p.extend_from_slice(&id.to_be_bytes());
    p.extend([0; 4]); // reserved
    p.extend(vec![0xBB; time]); // duration
    p.extend([0; 8]); // reserved
    p.extend([0, 0, 0, 0, 1, 0, 0, 0]); // layer, alternate group, volume, reserved
    let at = p.len() + 8;
    for v in matrix {
        p.extend_from_slice(&v.to_be_bytes());
    }
    p.extend_from_slice(&(64u32 << 16).to_be_bytes());
    p.extend_from_slice(&(32u32 << 16).to_be_bytes());
    (boxed(b"tkhd", &p), at)
}

fn hdlr(handler: &[u8; 4]) -> Vec<u8> {
    let mut p = vec![0; 8];
    p.extend_from_slice(handler);
    p.extend([0; 13]);
    boxed(b"hdlr", &p)
}

/// A `trak` (its `tkhd`, then `mdia` with `hdlr`), and where its matrix starts within it.
fn trak(tkhd: (Vec<u8>, usize), handler: &[u8; 4]) -> (Vec<u8>, usize) {
    let (head, at) = tkhd;
    let mdia = boxed(b"mdia", &[boxed(b"mdhd", &[0; 24]), hdlr(handler)].concat());
    (boxed(b"trak", &[head, mdia].concat()), at + 8)
}

/// `ftyp`, then `parts` in order; the offsets in the file each part starts at.
fn file(parts: &[Vec<u8>]) -> (Vec<u8>, Vec<usize>) {
    let mut out = boxed(b"ftyp", b"isom\0\0\0\0isom");
    let mut starts = Vec::new();
    for p in parts {
        starts.push(out.len());
        out.extend_from_slice(p);
    }
    (out, starts)
}

/// A moov with a sound track 1 and a picture track 2 (version `v`), and the picture matrix's
/// offset within the moov.
fn moov(v: u8, matrix: [i32; 9], large: bool) -> (Vec<u8>, usize) {
    let (sound, _) = trak(tkhd(0, 1, IDENTITY), b"soun");
    let (picture, at) = trak(tkhd(v, 2, matrix), b"vide");
    let mvhd = boxed(b"mvhd", &[0; 100]);
    let body = [mvhd.clone(), sound.clone(), picture].concat();
    let head = if large { 16 } else { 8 };
    let at = head + mvhd.len() + sound.len() + at;
    let out = if large {
        boxed64(b"moov", &body)
    } else {
        boxed(b"moov", &body)
    };
    (out, at)
}

fn found(bytes: &[u8], id: u32) -> Result<Matrix> {
    find(&mut Cursor::new(bytes), bytes.len() as u64, id)
}

/// The picture track's matrix, found by its track ID: in a `moov` before or after the media,
/// `tkhd` version 0 or 1, 32- or 64-bit box sizes, an `mdat` that runs to the end (size 0).
#[test]
fn the_matrix_is_found_by_track_id_wherever_the_moov_is() {
    let turned = turn_matrix(1);
    for v in [0, 1] {
        for large in [false, true] {
            let (moov, at) = moov(v, turned, large);
            let mdat = boxed(b"mdat", &[0xCC; 300]);
            let mdat64 = boxed64(b"mdat", &[0xCC; 300]);
            let mut to_end = 0u32.to_be_bytes().to_vec();
            to_end.extend_from_slice(b"mdat");
            to_end.extend([0xCC; 50]);
            for (parts, k) in [
                (vec![moov.clone(), mdat.clone()], 0),
                (vec![mdat.clone(), moov.clone()], 1),
                (vec![mdat64.clone(), moov.clone(), to_end.clone()], 1),
            ] {
                let (bytes, starts) = file(&parts);
                let case = format!("v{v} large {large} moov at part {k}");
                let m = found(&bytes, 2).unwrap_or_else(|e| panic!("{case}: {e:#}"));
                assert_eq!(m.at, (starts[k] + at) as u64, "{case}");
                assert_eq!(m.values, turned, "{case}");
                assert_eq!(m.quarters(), Some(1), "{case}");
                // The sound track is no picture; a track that is not there is not found.
                assert!(found(&bytes, 1).is_err(), "{case}");
                assert!(found(&bytes, 3).is_err(), "{case}");
            }
        }
    }
}

/// Anything odd is "cannot", never a guess and never a panic: a file cut short anywhere, a box
/// smaller than its header or past its parent, two `moov`s, no `moov`.
#[test]
fn a_damaged_or_odd_file_is_refused() {
    let (moov, _) = moov(0, IDENTITY, false);
    let (bytes, starts) = file(&[moov.clone(), boxed(b"mdat", &[0; 64])]);
    for cut in 0..bytes.len() {
        // Cut right after the moov, the file is whole boxes: a file without media, but sound.
        let whole = cut == starts[1];
        assert_eq!(found(&bytes[..cut], 2).is_ok(), whole, "cut at {cut}");
    }
    let (two, _) = file(&[moov.clone(), moov.clone()]);
    assert!(found(&two, 2).is_err(), "two moov boxes");
    let (none, _) = file(&[boxed(b"mdat", &[0; 64])]);
    assert!(found(&none, 2).is_err(), "no moov");
    let mut tiny = bytes.clone();
    let moov_at = 20; // after ftyp (8 + 12)
    tiny[moov_at..moov_at + 4].copy_from_slice(&4u32.to_be_bytes());
    assert!(found(&tiny, 2).is_err(), "a box smaller than its header");
    let mut past = bytes.clone();
    // The first trak inside the moov claims more than the moov holds.
    let trak_at = moov_at + 8 + 108;
    assert_eq!(&past[trak_at + 4..trak_at + 8], b"trak");
    past[trak_at..trak_at + 4].copy_from_slice(&100_000u32.to_be_bytes());
    assert!(found(&past, 2).is_err(), "a box past its parent");
}

/// A pure turn — the 2×2 part a quarter rotation, no perspective, `w` 1.0 — reads as its
/// quarters clockwise (ffmpeg's matrices: counter-clockwise 90 is a=0 b=−1 c=1 d=0), whatever
/// its translation (a phone writes one); a mirror, a scale or a perspective is none.
#[test]
fn only_a_pure_turn_reads_as_quarters() {
    let m = |values| Matrix { at: 0, values };
    assert_eq!(turn_matrix(0), IDENTITY);
    assert_eq!(turn_matrix(1), [0, ONE, 0, -ONE, 0, 0, 0, 0, W]);
    assert_eq!(turn_matrix(2), [-ONE, 0, 0, 0, -ONE, 0, 0, 0, W]);
    assert_eq!(turn_matrix(3), [0, -ONE, 0, ONE, 0, 0, 0, 0, W]);
    for q in 0..4 {
        assert_eq!(m(turn_matrix(q)).quarters(), Some(q));
        assert_eq!(turn_matrix(q + 4), turn_matrix(q));
    }
    let phone = [0, ONE, 0, -ONE, 0, 0, 1080 << 16, 0, W];
    assert_eq!(m(phone).quarters(), Some(1));
    for odd in [
        [-ONE, 0, 0, 0, ONE, 0, 0, 0, W],        // mirrored
        [2 * ONE, 0, 0, 0, 2 * ONE, 0, 0, 0, W], // scaled
        [ONE, 0, 1, 0, ONE, 0, 0, 0, W],         // perspective
        [ONE, 0, 0, 0, ONE, 0, 0, 0, W / 2],     // w not 1.0
        [0; 9],
    ] {
        assert_eq!(m(odd).quarters(), None, "{odd:?}");
    }
}

/// The patch writes the 36 matrix bytes of that track and nothing else; a matrix that is not a
/// pure turn is refused and the file left as it was.
#[test]
fn the_patch_changes_the_matrix_bytes_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let (moov, at) = moov(0, IDENTITY, false);
    let (bytes, starts) = file(&[boxed(b"mdat", &[0x5A; 999]), moov]);
    let path = tmp.path().join("a.mp4");
    for q in [1u8, 2, 3, 0] {
        std::fs::write(&path, &bytes).unwrap();
        let before = patch(&path, 2, q).unwrap();
        assert_eq!(before.values, IDENTITY);
        let after = std::fs::read(&path).unwrap();
        assert_eq!(after.len(), bytes.len());
        let at = starts[1] + at;
        for (i, (a, b)) in bytes.iter().zip(&after).enumerate() {
            if a != b {
                assert!((at..at + 36).contains(&i), "q {q}: byte {i} changed");
            }
        }
        let now = found(&after, 2).unwrap();
        assert_eq!(now.values, turn_matrix(q));
        assert_eq!(now.quarters(), Some(q));
    }
    let (odd, _) = file(&[moov_with(-ONE)]);
    std::fs::write(&path, &odd).unwrap();
    let err = patch(&path, 2, 1).unwrap_err();
    assert!(format!("{err:#}").contains("not a plain turn"), "{err:#}");
    assert_eq!(std::fs::read(&path).unwrap(), odd);
}

/// A moov whose picture matrix is mirrored by `a`.
fn moov_with(a: i32) -> Vec<u8> {
    moov(0, [a, 0, 0, 0, ONE, 0, 0, 0, W], false).0
}
