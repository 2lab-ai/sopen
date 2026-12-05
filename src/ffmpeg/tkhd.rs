//! An MP4 / MOV track's display matrix (its `tkhd` box), read and written in place (VW-orient,
//! research A "MP4/MOV"): a turn alone is saved as these 36 bytes of a byte-exact copy, which
//! every player measured applies (AVFoundation, Chrome, Firefox, WebKit; mpv, VLC from source).
//!
//! The box tree is walked by its headers alone — seeking, never reading the media — with every
//! child held inside its parent and every size checked against what is there: anything odd (a
//! box cut short, two `moov`s, a compressed `cmov`, no such track) is a refusal, never a guess.
//! The matrix is nine big-endian 32-bit numbers, `a b u c d v x y w`: `a b c d` and the
//! translation `x y` in 16.16, `u v w` in 2.30 (ISO/IEC 14496-12 §8.3.2, QuickTime's `tkhd`).

use anyhow::{bail, ensure, Context, Result};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// 1.0 in 16.16 (`a b c d x y`).
const ONE: i32 = 0x1_0000;
/// 1.0 in 2.30 (`w`).
const W_ONE: i32 = 0x4000_0000;
/// The matrix's size in bytes.
pub const MATRIX_LEN: u64 = 36;

/// A track's display matrix as the file holds it: where its 36 bytes are, and what they say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matrix {
    pub at: u64,
    pub values: [i32; 9],
}

impl Matrix {
    /// The picture's turn, in quarters clockwise, when the matrix is a plain turn: `a b c d` a
    /// quarter rotation, no perspective (`u v` 0, `w` 1.0). Its translation is not looked at —
    /// a phone writes one beside a turn; players turn by the 2×2 part (ffmpeg's
    /// `av_display_rotation_get` too). `None` for a mirror, a scale or a perspective.
    pub fn quarters(&self) -> Option<u8> {
        let [a, b, u, c, d, v, _, _, w] = self.values;
        if (u, v, w) != (0, 0, W_ONE) {
            return None;
        }
        (0..4).find(|&q| {
            let [ta, tb, _, tc, td, ..] = turn_matrix(q);
            (a, b, c, d) == (ta, tb, tc, td)
        })
    }
}

/// The matrix of a turn of `quarters` clockwise (taken modulo 4), as ffmpeg writes it for
/// `-display_rotation` (counter-clockwise 90 is `a=0 b=−1 c=1 d=0`, research A "Matrices"): no
/// translation.
pub fn turn_matrix(quarters: u8) -> [i32; 9] {
    let (a, b, c, d) = match quarters % 4 {
        0 => (ONE, 0, 0, ONE),
        1 => (0, ONE, -ONE, 0),
        2 => (-ONE, 0, 0, -ONE),
        _ => (0, -ONE, ONE, 0),
    };
    [a, b, 0, c, d, 0, 0, 0, W_ONE]
}

/// One box: its type, where its payload starts and where it ends.
#[derive(Debug, Clone, Copy)]
struct Header {
    kind: [u8; 4],
    body: u64,
    end: u64,
}

/// The boxes from `at` to `end` (a parent's payload, or the whole file), in order — each held
/// inside it, none smaller than its own header.
fn children<R: Read + Seek>(file: &mut R, mut at: u64, end: u64) -> Result<Vec<Header>> {
    let mut out = Vec::new();
    while at < end {
        ensure!(end - at >= 8, "a box header cut short at byte {at}");
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 8];
        file.read_exact(&mut head)
            .with_context(|| format!("a box header cut short at byte {at}"))?;
        let size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let kind = [head[4], head[5], head[6], head[7]];
        let (size, header) = match size {
            0 => (end - at, 8),
            1 => {
                ensure!(end - at >= 16, "a 64-bit box header cut short at byte {at}");
                let mut large = [0u8; 8];
                file.read_exact(&mut large)?;
                (u64::from_be_bytes(large), 16)
            }
            n => (n, 8),
        };
        ensure!(
            size >= header,
            "a box at byte {at} is smaller than its header"
        );
        let box_end = at
            .checked_add(size)
            .filter(|e| *e <= end)
            .with_context(|| format!("the box at byte {at} runs past its parent"))?;
        out.push(Header {
            kind,
            body: at + header,
            end: box_end,
        });
        at = box_end;
    }
    Ok(out)
}

/// The one child of type `kind` (none, or more than one, is a refusal).
fn only(boxes: &[Header], kind: &[u8; 4], within: &str) -> Result<Header> {
    let mut found = boxes.iter().filter(|b| &b.kind == kind);
    let first = found
        .next()
        .with_context(|| format!("no {} in {within}", String::from_utf8_lossy(kind)))?;
    ensure!(
        found.next().is_none(),
        "two {} boxes in {within}",
        String::from_utf8_lossy(kind)
    );
    Ok(*first)
}

/// Reads `n` bytes at `at`, all of them inside `end`.
fn read_at<R: Read + Seek>(file: &mut R, at: u64, n: usize, end: u64) -> Result<Vec<u8>> {
    ensure!(
        at + n as u64 <= end,
        "a field at byte {at} runs past its box"
    );
    file.seek(SeekFrom::Start(at))?;
    let mut out = vec![0u8; n];
    file.read_exact(&mut out)?;
    Ok(out)
}

/// The display matrix of track `track_id` in `file` (`len` bytes), a picture track (its `hdlr`
/// says `vide`): the one `moov`, its `trak` whose `tkhd` (version 0 or 1) holds that ID.
pub fn find<R: Read + Seek>(file: &mut R, len: u64, track_id: u32) -> Result<Matrix> {
    let top = children(file, 0, len)?;
    let moov = only(&top, b"moov", "the file")?;
    let mut matched = Vec::new();
    for trak in children(file, moov.body, moov.end)?
        .into_iter()
        .filter(|b| &b.kind == b"trak")
    {
        let inside = children(file, trak.body, trak.end)?;
        let tkhd = only(&inside, b"tkhd", "a track")?;
        let version = read_at(file, tkhd.body, 1, tkhd.end)?[0];
        // version, flags; times and the ID; reserved, duration; reserved, layer, alternate
        // group, volume, reserved — then the matrix.
        let (id_at, matrix_at) = match version {
            0 => (12, 40),
            1 => (20, 52),
            v => bail!("a tkhd of version {v}"),
        };
        let id = read_at(file, tkhd.body + id_at, 4, tkhd.end)?;
        if u32::from_be_bytes([id[0], id[1], id[2], id[3]]) != track_id {
            continue;
        }
        let at = tkhd.body + matrix_at;
        let raw = read_at(file, at, MATRIX_LEN as usize, tkhd.end)?;
        let mut values = [0i32; 9];
        for (k, v) in values.iter_mut().enumerate() {
            *v = i32::from_be_bytes([raw[4 * k], raw[4 * k + 1], raw[4 * k + 2], raw[4 * k + 3]]);
        }
        let mdia = only(&inside, b"mdia", "a track")?;
        let hdlr = only(
            &children(file, mdia.body, mdia.end)?,
            b"hdlr",
            "a track's mdia",
        )?;
        // version, flags, pre-defined — then the handler type.
        let handler = read_at(file, hdlr.body + 8, 4, hdlr.end)?;
        ensure!(
            handler == b"vide",
            "track {track_id} is not a picture track ({})",
            String::from_utf8_lossy(&handler)
        );
        matched.push(Matrix { at, values });
    }
    match matched[..] {
        [one] => Ok(one),
        [] => bail!("no picture track {track_id} in the file"),
        _ => bail!("two tracks with ID {track_id} in the file"),
    }
}

/// The file at `path` (a copy of sopen's own, never the original): track `track_id`'s matrix
/// set to a turn of `quarters` clockwise — its 36 bytes, nothing else — and read back. Refused,
/// the file untouched, where the matrix found is not a plain turn (a mirror, a scale): what it
/// was is returned.
pub fn patch(path: &Path, track_id: u32, quarters: u8) -> Result<Matrix> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let len = file.metadata()?.len();
    let found = find(&mut file, len, track_id)?;
    ensure!(
        found.quarters().is_some(),
        "the picture track's display matrix is not a plain turn ({:?})",
        found.values
    );
    let mut bytes = Vec::with_capacity(MATRIX_LEN as usize);
    for v in turn_matrix(quarters) {
        bytes.extend_from_slice(&v.to_be_bytes());
    }
    file.seek(SeekFrom::Start(found.at))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    let now = find(&mut file, len, track_id)?;
    ensure!(
        now.at == found.at && now.quarters() == Some(quarters % 4),
        "the display matrix did not read back as written"
    );
    Ok(found)
}

#[cfg(test)]
mod tests;
