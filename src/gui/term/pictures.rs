//! Pictures in the terminal (10 §8; TP-kitty, a cut of X7-pick and X7-draw): which protocol draws
//! a picture region ([`pick`]), and kitty's graphics protocol, in-band ([`Kitty`]).
//!
//! - **The pick** at start ([`pick`]): kitty's graphics query (`a=q`) is in the start's one round
//!   trip (`term::PROBE`, before the device attributes, whose answer ends it); its `OK` is kitty,
//!   no `OK` none. `SOPEN_PICTURES` (the environment) or else `pictures` (the config), `kitty` or
//!   `none`, overrides the pick ([`setting`]); any other value is an error before the terminal is
//!   taken. An answer is not proof of drawing (10 §8, T20): herdr (`HC_TERMINAL_ID` in its panes)
//!   parses kitty's frames whether or not it draws them, and its `TERM_PROGRAM` says ghostty — no
//!   environment picks kitty here, only that `OK`, and the help says when the variable was seen.
//!   With none every picture region is its hand-off box, as before. iTerm2's protocol, sixel, half
//!   blocks and the temp-file fast path are later units (10 §17's X7-pick and X7-draw rows).
//! - **The cell's size** in pixels ([`cell_size`]): at start the terminal's answer to `CSI 16 t`,
//!   else the window size's pixel fields over its cells (`TIOCGWINSZ`) when they are not zero,
//!   else 8×16; after a resize the window size's first ([`resized_cell_size`]: a font size
//!   changed is a resize), else the start's answer, else 8×16.
//! - **Drawing** ([`Kitty::frame`]): a picture is sent once per picture and size — fitted to its
//!   region's pixels (its cells × the cell's size), its aspect kept, centred on the picture's black
//!   as the window paints it ([`fitted`]): scaled down into them, or a smaller one magnified by
//!   nearest neighbour as the window's texture is, by its whole factor, on a canvas of the
//!   region's shape with even margins that the terminal stretches by the rest (less than 2) —
//!   RGBA zlib-compressed at its default level, base64 in chunks of at most 4096 ([`transmit`]), with
//!   `q=2` on each so the terminal answers nothing — and placed at its region's
//!   top-left cell over all its cells ([`place`]; `C=1`, the cursor stays) only when it is new or
//!   has moved: a frame where nothing changed sends nothing for it. A region a cell layer covers
//!   any cell of (a dialog, the key help) has its placement deleted ([`unplace`]: the data kept,
//!   so it is placed again without being sent once the layer is gone) and the cells show as they
//!   are; a region gone frees its picture ([`free`]). Before a whole reprint (`CSI 2 J`, which in
//!   kitty frees every picture on screen [M: kitty 0.51.1]) every picture is deleted and sent
//!   again after it ([`Kitty::delete_all`]); leaving the terminal deletes them all
//!   ([`Kitty::leave`]): a switch, the end, a panic or a signal.

use crate::config::Pictures;
use crate::gui::cells::{Cells, Picture};
use crate::gui::chrome;
use anyhow::{bail, Result};
use image::imageops::FilterType;
use image::RgbaImage;
use std::io::Write;

/// The image id of the start's query (any number: `a=q` stores nothing): [`query!`]'s `i`.
pub(crate) const QUERY_ID: u32 = 31;

/// Kitty's graphics query (10 §8): a 1×1 RGB picture sent directly, asked about and stored
/// nowhere; a terminal that has the protocol answers `ESC _ G i=31;OK ESC \`, one that has not
/// ignores it. A macro, so the start's round trip (`term::PROBE`) is one literal with it.
macro_rules! query {
    () => {
        "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\"
    };
}
pub(crate) use query;

/// [`query!`] as a string (the tests).
#[cfg(test)]
pub(crate) const QUERY: &str = query!();

/// The cell's size in pixels when the terminal says nothing of it (10 §8 [추정]).
pub(crate) const CELL_PX: (u16, u16) = (8, 16);

/// The most base64 a chunk of a transmit carries (kitty's own bound).
pub(crate) const CHUNK: usize = 4096;

/// Where the protocol in force came from (the help says it, [`Pick::line`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    /// The start's query: whether it was answered `OK`, and whether `HC_TERMINAL_ID` was set
    /// (herdr, T20), where only that answer counts.
    Answer { ok: bool, herdr: bool },
    /// `SOPEN_PICTURES`.
    Variable,
    /// The config's `pictures`.
    Config,
}

/// The protocol in force and where it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pick {
    pub pictures: Pictures,
    pub from: From,
}

impl Pick {
    /// The help's line (F1 in the terminal): `pictures: kitty (answered)`.
    pub fn line(&self) -> String {
        let from = match self.from {
            From::Answer { ok: true, herdr } => with_herdr("answered", herdr),
            From::Answer { ok: false, herdr } => with_herdr("no answer", herdr),
            From::Variable => "SOPEN_PICTURES".to_string(),
            From::Config => "the config's pictures".to_string(),
        };
        format!("pictures: {} ({from})", self.pictures.word())
    }
}

fn with_herdr(said: &str, herdr: bool) -> String {
    match herdr {
        true => format!("{said}; HC_TERMINAL_ID is set"),
        false => said.to_string(),
    }
}

/// The owner's setting, if any: `SOPEN_PICTURES` (`env`; empty is unset), else the config's
/// `pictures`. A value of `SOPEN_PICTURES` other than `kitty` and `none` is an error (the
/// config's own is one when the file is read).
pub(crate) fn setting(env: Option<&str>, config: Option<Pictures>) -> Result<Option<Pick>> {
    let pictures = match env.filter(|v| !v.is_empty()) {
        Some("kitty") => Pictures::Kitty,
        Some("none") => Pictures::None,
        Some(other) => bail!("SOPEN_PICTURES must be kitty or none (got '{other}')"),
        None => {
            return Ok(config.map(|pictures| Pick {
                pictures,
                from: From::Config,
            }))
        }
    };
    Ok(Some(Pick {
        pictures,
        from: From::Variable,
    }))
}

/// The pick (10 §8, T20): the owner's `setting` when there is one; else kitty when the start's
/// query was answered `OK` (`ok`), none otherwise. `herdr` (`HC_TERMINAL_ID` is set) picks
/// nothing on its own — herdr's `OK` proves it parses kitty's frames, not that it draws them, and
/// it is taken as any terminal's — and is said with the source.
pub(crate) fn pick(ok: bool, herdr: bool, setting: Option<Pick>) -> Pick {
    if let Some(set) = setting {
        return set;
    }
    let pictures = match ok {
        true => Pictures::Kitty,
        false => Pictures::None,
    };
    Pick {
        pictures,
        from: From::Answer { ok, herdr },
    }
}

/// The cell's size in pixels (width, height) at start: the terminal's answer to `CSI 16 t`
/// (`answer`), else the window size's pixel fields over its cells (`winsize`: columns, rows, x
/// pixels, y pixels) when none of them is zero, else [`CELL_PX`].
pub(crate) fn cell_size(answer: Option<(u16, u16)>, winsize: Option<[u16; 4]>) -> (u16, u16) {
    (answer.filter(|&(w, h)| w > 0 && h > 0))
        .or_else(|| of_winsize(winsize))
        .unwrap_or(CELL_PX)
}

/// The cell's size after a resize: the window size's pixels over its cells first — a font made
/// larger in kitty is a resize, and the start's answer is stale then — else the start's answer
/// (`answer`), else [`CELL_PX`].
pub(crate) fn resized_cell_size(
    answer: Option<(u16, u16)>,
    winsize: Option<[u16; 4]>,
) -> (u16, u16) {
    of_winsize(winsize).unwrap_or_else(|| cell_size(answer, None))
}

/// The cell's size the window size's fields give, when none of them is zero.
fn of_winsize(winsize: Option<[u16; 4]>) -> Option<(u16, u16)> {
    match winsize {
        Some([cols, rows, x, y]) if cols > 0 && rows > 0 && x >= cols && y >= rows => {
            Some((x / cols, y / rows))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Kitty's graphics protocol.

/// One command: `ESC _ G <keys> [; <payload>] ESC \`.
fn command(keys: &str, payload: &str) -> String {
    match payload.is_empty() {
        true => format!("\x1b_G{keys}\x1b\\"),
        false => format!("\x1b_G{keys};{payload}\x1b\\"),
    }
}

/// `picture` sent as image `id`, nothing shown yet: RGBA (`f=32`) zlib-compressed (`o=z`, its
/// default level: a picture magnified by nearest neighbour repeats its rows, which the fast level
/// misses — 947 KB against 195 KB for kitty's 2170 × 1100 view of a 320 × 200 PNG [M]), base64 in
/// chunks of at most [`CHUNK`] — the first with the keys, each after it
/// with only `m` (`m=1` while more follow, `m=0` the last) and `q` — `q=2` on every chunk: the
/// terminal answers none of them, not even an error (an answer would reach the input as keys).
pub(crate) fn transmit(id: u32, picture: &RgbaImage) -> String {
    let (w, h) = picture.dimensions();
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    // A write into memory does not fail.
    let _ = z.write_all(picture.as_raw());
    let packed = z.finish().unwrap_or_default();
    let encoded = super::base64(&packed);
    let chunks: Vec<&str> = (0..encoded.len().max(1))
        .step_by(CHUNK)
        .map(|at| &encoded[at..(at + CHUNK).min(encoded.len())])
        .collect();
    let last = chunks.len() - 1;
    let mut out = String::with_capacity(encoded.len() + 64 * chunks.len());
    for (k, chunk) in chunks.into_iter().enumerate() {
        let m = u8::from(k < last);
        let keys = match k {
            0 => format!("a=t,f=32,s={w},v={h},o=z,i={id},q=2,m={m}"),
            _ => format!("m={m},q=2"),
        };
        out.push_str(&command(&keys, chunk));
    }
    out
}

/// Image `id`'s placement `p` at cells `at`: the cursor to its top-left cell, then the picture
/// over all of them (`c`, `r`), the cursor left where it was moved (`C=1`); a placement of that
/// id and number already there moves.
pub(crate) fn place(id: u32, p: u32, at: Cells) -> String {
    let keys = format!("a=p,i={id},p={p},c={},r={},C=1,q=2", at.width, at.height);
    format!("\x1b[{};{}H{}", at.y + 1, at.x + 1, command(&keys, ""))
}

/// Image `id`'s placement `p` deleted, the image kept (lower-case `d=i`).
pub(crate) fn unplace(id: u32, p: u32) -> String {
    command(&format!("a=d,d=i,i={id},p={p},q=2"), "")
}

/// Image `id` deleted, its placements and its data (upper-case `d=I`).
pub(crate) fn free(id: u32) -> String {
    command(&format!("a=d,d=I,i={id},q=2"), "")
}

/// Every picture on the screen deleted, its data with it (`d=A`).
pub(crate) const DELETE_ALL: &str = "\x1b_Ga=d,d=A,q=2\x1b\\";

/// `picture` as it is sent for a region of `w` × `h` pixels (its cells × the cell's size),
/// which the terminal stretches this canvas over (`c`, `r`): its aspect kept, every pixel opaque —
/// centred on the picture's black and laid over it (a transparent pixel shows that black, as the
/// window paints its own under the texture), so the cells under the region never show through.
///
/// - **No larger than the region** (it fills it at its size or less): scaled down into the
///   region's pixels with a triangle filter, at a whole pixel's offset from the centre at most.
/// - **Smaller**: magnified as the window magnifies its texture, by nearest neighbour — by the
///   whole factor k = ⌊fit⌋ here, each pixel a k × k block, and by the terminal for the rest of
///   it, at least 1 and less than 2 (kitty smooths that part) — on a canvas of the region's shape
///   at that scale, its margins even, so the picture's centre is the canvas's and the region's
///   (review round 2: a margin of an odd number of the picture's own pixels cannot be split, and
///   put a 2 × 1 picture in the top half of a square). A canvas side is the region's over the
///   rest of the factor, rounded to whole pixels: less than one in error, so the aspect is kept
///   within two of the region's pixels.
pub(crate) fn fitted(picture: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let back = chrome::PALETTE.picture_back;
    let back = image::Rgba([back.r(), back.g(), back.b(), 255]);
    let (pw, ph) = picture.dimensions();
    if pw == 0 || ph == 0 || w == 0 || h == 0 {
        return RgbaImage::from_pixel(w.max(1), h.max(1), back);
    }
    let fit = (f64::from(w) / f64::from(pw)).min(f64::from(h) / f64::from(ph));
    let scaled;
    let (canvas, shown) = if fit >= 1.0 {
        let k = (fit.floor() as u32).max(1);
        let rest = fit / f64::from(k);
        let (sw, sh) = (pw * k, ph * k);
        // Half of the canvas's room around the picture, whole pixels: even margins.
        let margin = |room: u32, n: u32| {
            ((f64::from(room) / rest - f64::from(n)) / 2.0)
                .round()
                .max(0.0) as u32
        };
        let canvas = (sw + 2 * margin(w, sw), sh + 2 * margin(h, sh));
        let shown = match k {
            1 => picture,
            _ => {
                scaled = image::imageops::resize(picture, sw, sh, FilterType::Nearest);
                &scaled
            }
        };
        (canvas, shown)
    } else {
        let side = |n: u32, room: u32| ((f64::from(n) * fit).round() as u32).clamp(1, room);
        let (sw, sh) = (side(pw, w), side(ph, h));
        scaled = image::imageops::resize(picture, sw, sh, FilterType::Triangle);
        ((w, h), &scaled)
    };
    let mut out = RgbaImage::from_pixel(canvas.0, canvas.1, back);
    let (sw, sh) = shown.dimensions();
    let (x, y) = ((canvas.0 - sw) / 2, (canvas.1 - sh) / 2);
    image::imageops::overlay(&mut out, shown, i64::from(x), i64::from(y));
    out
}

/// A picture region of a screen, as the terminal lays it (`term::compose`): its pixels, its
/// cells, and whether all of them show — no cell layer above it, no dialog's box, no status line
/// over any of them.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    pub picture: Picture,
    pub at: Cells,
    pub whole: bool,
}

/// A picture sent: its key, the pixels it was scaled to, its image id.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    key: u64,
    size: (u32, u32),
    id: u32,
}

/// A picture at a size: its key, and the pixels it is sent at.
type AtSize = (u64, (u32, u32));

/// A placement on screen: its image id and number, its cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placed {
    id: u32,
    p: u32,
    at: Cells,
}

/// Kitty's protocol in one terminal: what was sent and is placed there (see the module's
/// header).
#[derive(Debug)]
pub(crate) struct Kitty {
    /// The cell's size in pixels ([`cell_size`]).
    pub cell: (u16, u16),
    next: u32,
    sent: Vec<Sent>,
    placed: Vec<Placed>,
}

impl Kitty {
    pub fn new(cell: (u16, u16)) -> Kitty {
        Kitty {
            cell,
            next: 1,
            sent: vec![],
            placed: vec![],
        }
    }

    /// The pixels a picture is sent at for cells `at`.
    fn size_of(&self, at: Cells) -> (u32, u32) {
        (
            u32::from(at.width) * u32::from(self.cell.0),
            u32::from(at.height) * u32::from(self.cell.1),
        )
    }

    /// One frame's pictures (`shown`, every picture region of the screen): the bytes before its
    /// cells are printed — placements no longer wanted deleted, pictures no region declares any
    /// more freed — and after them — what is new sent, what is new or moved placed. A region
    /// with no cells is nothing.
    pub fn frame(&mut self, shown: &[Shown]) -> (String, String) {
        let shown: Vec<&Shown> = shown.iter().filter(|s| !s.at.is_empty()).collect();
        let declared: Vec<AtSize> = (shown.iter())
            .map(|s| (s.picture.key, self.size_of(s.at)))
            .collect();
        let mut before = String::new();
        let mut freed = vec![];
        self.sent.retain(|s| {
            let keep = declared.contains(&(s.key, s.size));
            if !keep {
                before.push_str(&free(s.id));
                freed.push(s.id);
            }
            keep
        });
        self.placed.retain(|p| !freed.contains(&p.id));
        // The placements this frame wants — a whole region's each — numbered among those of one
        // picture at one size.
        let mut wanted: Vec<(&Shown, AtSize, u32)> = vec![];
        for (s, &want) in shown.iter().zip(&declared) {
            if s.whole {
                let n = wanted.iter().filter(|(_, w, _)| *w == want).count();
                wanted.push((s, want, n as u32 + 1));
            }
        }
        let id_of = |sent: &[Sent], (key, size): AtSize| {
            (sent.iter())
                .find(|s| s.key == key && s.size == size)
                .map(|s| s.id)
        };
        let sent = self.sent.clone();
        self.placed.retain(|pl| {
            let keep =
                (wanted.iter()).any(|&(_, w, p)| p == pl.p && id_of(&sent, w) == Some(pl.id));
            if !keep {
                before.push_str(&unplace(pl.id, pl.p));
            }
            keep
        });
        let mut after = String::new();
        for (s, want, p) in wanted {
            let id = match id_of(&self.sent, want) {
                Some(id) => id,
                None => {
                    let id = self.next;
                    self.next = self.next.checked_add(1).unwrap_or(1);
                    let (w, h) = want.1;
                    after.push_str(&transmit(id, &fitted(&s.picture.pixels, w, h)));
                    self.sent.push(Sent {
                        key: want.0,
                        size: want.1,
                        id,
                    });
                    id
                }
            };
            match self.placed.iter_mut().find(|pl| pl.id == id && pl.p == p) {
                Some(pl) if pl.at == s.at => {}
                Some(pl) => {
                    pl.at = s.at;
                    after.push_str(&place(id, p, s.at));
                }
                None => {
                    self.placed.push(Placed { id, p, at: s.at });
                    after.push_str(&place(id, p, s.at));
                }
            }
        }
        (before, after)
    }

    /// Every picture sent deleted, its placements and its data, and forgotten: before a whole
    /// reprint, whose `CSI 2 J` kitty frees them with anyway — so it is said, and each is sent
    /// again after it.
    pub fn delete_all(&mut self) -> String {
        let out = self.sent.iter().map(|s| free(s.id)).collect();
        self.sent.clear();
        self.placed.clear();
        out
    }

    /// Leaving the terminal (a switch, the end, a panic, a signal): every picture deleted —
    /// each sent one, then all on screen — before the terminal is given back.
    pub fn leave(&mut self) -> String {
        let mut out = self.delete_all();
        out.push_str(DELETE_ALL);
        out
    }
}

#[cfg(test)]
mod tests;
