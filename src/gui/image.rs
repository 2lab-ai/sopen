//! The image window (spec §6): fit/zoom/pan, a rectangle in image pixels, Crop, Pixelize,
//! Cut / Copy / Paste through the system clipboard ([`clip`]), Undo/Redo, Save (backup first,
//! conflict-checked overwrite), Save copy (a new sibling) and Save As (a new local file, 07 §7).
//!
//! [`Doc`] is the edit model (decode, ops, history, encode) and [`ImageFile`] the write side
//! (`file.rs`); both are window-free, so the tests and the `SOPEN_AUTOSAVE` hook run the exact
//! code the window's buttons run.
//!
//! Every unsaved edit is also kept on the local disk (07 §3, §8): [`Doc`] records each one as an
//! [`Edit`], the window writes them, with the pasted pictures, to the session's journal, and the
//! next open offers the journals of sessions that ended without a Save back — Restore replays
//! the edits on the file as decoded again, once its whole SHA-256 is the one they were made on.
//! While a Save, a Save copy or Save As runs the picture takes no edit, undo or redo (07 §10).
//!
//! As the file browser's preview (02 §4.2, [`embed_preview`]) the window shows the picture fitted,
//! without toolbars, rows or prompt, and takes no input; [`dimensions`] and
//! [`Doc::decode_checked`] are the preview's budget checks (the header before the decode, a stop
//! at every read of it), [`fitted`] the picture it shows, made off the window's thread.
//!
//! In a terminal (`sopen --tui`, 10 §8, TP-kitty) its frame, status row and rows to read whole are
//! cells and the picture a region that carries its pixels (`cells::picture`), which the terminal
//! draws where it can; the toolbar is one row, [`CROP_IN_THE_WINDOW`]: its edits are the window's
//! (F12). No zoom, pan or selection there. A window keeps its egui as before.
//!
//! A file at a revision (03 §6.3, [`super::Window::set_read_only`]) is shown as any other, but
//! read-only: the picture's own read-only reason is [`AT_A_REVISION`] then, so no edit, Save,
//! Save copy or Save As starts, and no journal is kept or looked for.

pub mod clip;
mod file;
mod orient;
pub mod probe;
pub mod walk;

pub(in crate::gui) use file::failed;
pub use file::{ImageFile, Saved, CANNOT_REPLACE};

use super::display::SpanKey;
use super::fonts::{self, Face};
use super::zoom::{self, View};
use super::{binary, save_as};
use super::{Hooks, Map, Op, Origin, Outcome, Selection, Status};
use crate::journal;
use crate::stream::{Mark, ReadError, Reader, ReaderKind, Source};
use anyhow::{anyhow, bail, Context as _, Result};
use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, TextureHandle, Vec2};
use image::{
    AnimationDecoder, DynamicImage, ImageBuffer, ImageDecoder, ImageEncoder, ImageFormat,
    ImageReader, Pixel, Primitive,
};
use num_traits::ToPrimitive;
use sha2::{Digest as _, Sha256};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, SystemTime};

/// Default pixelize block, in image pixels.
pub const DEFAULT_BLOCK: u32 = 16;
/// Why a window that shows a file at a revision saves nothing (03 §6.3, 03:578): what its Save,
/// Save copy, Save As and Export say, on hover and when asked for — the image, hex and media
/// windows' ([`super::Window::set_read_only`]).
pub const AT_A_REVISION: &str = "a file at a revision has no place to be saved";
/// The window's title in its frame, in the manner of PC Shell's `File Edit`.
const TITLE: &str = "Image Edit";
/// Every image window made in this process so far ([`ImageWindow::generation`]).
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// What a terminal shows in place of the toolbar (TP-kitty): the edits are the window's until its
/// chrome is cells (10 §17's X6-image).
pub(crate) const CROP_IN_THE_WINDOW: &str = "crop and pixelize: F12 in the window";
/// Undo history bound: whichever of these is hit first drops the oldest step.
const HISTORY_STEPS: usize = 32;
const HISTORY_BYTES: usize = 1 << 30;

// ---------------------------------------------------------------------------------------------
// The edit model.

pub struct Doc {
    pub img: DynamicImage,
    pub format: ImageFormat,
    icc: Option<Vec<u8>>,
    /// Exif with the orientation reset: the pixels are stored upright (orientation applied on
    /// open), so writing the original tag back would rotate the image a second time.
    exif: Option<Vec<u8>>,
    /// Why the image cannot be edited or saved (animated images), if so.
    pub read_only: Option<String>,
    /// Metadata in the file that Save does not carry over (`XMP`, `2 text chunks`, …).
    pub foreign: Vec<String>,
    /// Metadata that could not be read or would be rejected by the encoder, one sentence each
    /// (`ICC profile not kept: …`).
    pub lost: Vec<String>,
    /// Each picture Undo and Redo bring back, with how it stands to the file.
    undo: Vec<(DynamicImage, Shape)>,
    redo: Vec<(DynamicImage, Shape)>,
    /// How the picture on screen stands to the file (VW-orient).
    shape: Shape,
    /// The file's bytes as last written — as opened until a Save lands — for a JPEG or a TIFF:
    /// what a picture that is the file turned, and nothing else, is saved as, by its orientation
    /// tag alone ([`orient`]). `None` for other formats, and where a Save landed whose bytes this
    /// picture does not know.
    source: Option<Arc<Vec<u8>>>,
    /// A read-only picture's turn, on screen only (owner message 36: a turn is always possible in
    /// a viewer; nothing of a read-only picture is saved or kept).
    shown_turn: u8,
    /// A Save whose outcome is unknown may have landed (07 §3.1): until it is found, or found
    /// not to have, no picture is known to be the file's — the shapes and the file's bytes stay
    /// what they were, so the next Save writes a turn the same way.
    unknown: bool,
    /// Bumped by every change; `saved_rev` is the revision in the original file, `copied_rev`
    /// the one last written by Save copy.
    rev: u64,
    saved_rev: u64,
    copied_rev: u64,
    /// The operations that make the picture from the file as opened or last saved: what the
    /// journal keeps (07 §3).
    trail: Trail,
}

/// How a picture stands to the file (VW-orient): turned `turned` quarters clockwise from the
/// file's picture, and — `pure` — nothing else; a crop, a pixelize, a cut or a paste on the way
/// keeps the turn (none of them turns the frame) and makes it not pure. A pure picture turned 0
/// is the file's own: nothing to save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shape {
    turned: u8,
    pure: bool,
}

impl Shape {
    const FILE: Shape = Shape {
        turned: 0,
        pure: true,
    };
}

/// One edit as the journal keeps it (07 §3 `edits`, one line each): what it did, with every
/// choice it was made with, so that replaying it on the decoded file gives the same pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Crop {
        rect: [u32; 4],
    },
    Pixelize {
        rect: [u32; 4],
        block: u32,
    },
    /// The rectangle left in `fill`.
    Cut {
        rect: [u32; 4],
        fill: clip::Colour,
    },
    /// A picture laid into `rect` as `fit` says, `background` around it.
    Paste {
        rect: [u32; 4],
        fit: clip::Fit,
        background: clip::Colour,
        picture: Arc<Picture>,
    },
    Text {
        rect: [u32; 4],
        colour: clip::Colour,
        size: clip::TextSize,
        text: String,
    },
    /// The picture turned `quarters` quarters clockwise (`R` 1, `L` 3; VW-orient).
    Turn {
        quarters: u8,
    },
}

/// A pasted picture: its pixels, and the PNG the journal keeps of it (`paste-<sha256>.png`),
/// made once, when it is first kept.
#[derive(Debug)]
pub struct Picture {
    pub rgba: image::RgbaImage,
    png: std::sync::OnceLock<journal::Paste>,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.rgba == other.rgba
    }
}

impl Picture {
    fn new(rgba: image::RgbaImage) -> Arc<Self> {
        Arc::new(Self {
            rgba,
            png: std::sync::OnceLock::new(),
        })
    }

    /// The PNG as the journal keeps it (lossless, 8-bit RGBA: decoding it gives the pixels).
    pub fn paste(&self) -> Result<&journal::Paste> {
        if let Some(paste) = self.png.get() {
            return Ok(paste);
        }
        let (w, h) = self.rgba.dimensions();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(self.rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .context("cannot keep the pasted picture")?;
        Ok(self.png.get_or_init(|| journal::Paste::new(png)))
    }
}

fn colour_text([r, g, b, a]: clip::Colour) -> String {
    format!("{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn parse_colour(text: &str) -> Result<clip::Colour> {
    let ok = text.len() == 8 && text.bytes().all(|c| c.is_ascii_hexdigit());
    anyhow::ensure!(ok, "'{text}' is not a colour (RRGGBBAA)");
    let byte = |i: usize| u8::from_str_radix(&text[i..i + 2], 16).unwrap_or_default();
    Ok([byte(0), byte(2), byte(4), byte(6)])
}

fn parse_sha(text: &str) -> Result<journal::Sha> {
    let ok = text.len() == 64 && text.bytes().all(|c| c.is_ascii_hexdigit());
    anyhow::ensure!(ok, "'{text}' is not a SHA-256");
    let mut sha = [0u8; 32];
    for (i, byte) in sha.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap_or_default();
    }
    Ok(sha)
}

/// Pasted text on one line: `%`, control characters and line breaks as `%XX`.
fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '%' || c.is_control() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn unescape_text(text: &str) -> Result<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex: Vec<u8> = bytes.by_ref().take(2).collect();
            let byte = std::str::from_utf8(&hex)
                .ok()
                .filter(|h| h.len() == 2)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .context("a broken %XX escape")?;
            out.push(byte);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).context("the text is not UTF-8")
}

impl Edit {
    /// Whether it can be applied to a picture of `size`, and the size it leaves: what the
    /// model's own checks refuse (a rectangle outside the picture, an empty paste, blank text)
    /// refused here first.
    fn fits(&self, (w, h): (u32, u32)) -> Result<(u32, u32)> {
        let rect = match self {
            Edit::Turn { quarters: 1 | 3 } => return Ok((h, w)),
            Edit::Turn { quarters: 2 } => return Ok((w, h)),
            Edit::Turn { quarters } => bail!("a turn of {quarters} quarters"),
            Edit::Crop { rect }
            | Edit::Pixelize { rect, .. }
            | Edit::Cut { rect, .. }
            | Edit::Paste { rect, .. }
            | Edit::Text { rect, .. } => *rect,
        };
        let [x, y, rw, rh] = rect;
        if rw == 0 || rh == 0 || x.saturating_add(rw) > w || y.saturating_add(rh) > h {
            bail!("rectangle {x},{y} {rw}×{rh} is outside the {w}×{h} image");
        }
        match self {
            Edit::Crop { .. } => return Ok((rw, rh)),
            Edit::Paste { picture, .. }
                if picture.rgba.width() == 0 || picture.rgba.height() == 0 =>
            {
                bail!("the pasted picture is empty")
            }
            Edit::Text { text, .. } if text.trim().is_empty() => bail!("the pasted text is blank"),
            _ => {}
        }
        Ok((w, h))
    }

    /// Its journal line: `crop X,Y,W,H`, `pixelize X,Y,W,H,BLOCK`, `cut X,Y,W,H,FILL`,
    /// `paste X,Y,W,H,MODE,BACKGROUND,SHA256` (MODE `stretch`, `fit` or `1:1`) and
    /// `text X,Y,W,H,COLOUR,SIZE,TEXT` (SIZE `fill` or `px=N`; TEXT escaped), colours as
    /// `RRGGBBAA`. A paste's picture is kept beside it under its hash ([`Picture::paste`]).
    pub fn line(&self) -> Result<String> {
        let at = |[x, y, w, h]: [u32; 4]| format!("{x},{y},{w},{h}");
        Ok(match self {
            Edit::Turn { quarters } => format!("turn {quarters}"),
            Edit::Crop { rect } => format!("crop {}", at(*rect)),
            Edit::Pixelize { rect, block } => format!("pixelize {},{block}", at(*rect)),
            Edit::Cut { rect, fill } => format!("cut {},{}", at(*rect), colour_text(*fill)),
            Edit::Paste {
                rect,
                fit,
                background,
                picture,
            } => format!(
                "paste {},{},{},{}",
                at(*rect),
                fit.name(),
                colour_text(*background),
                crate::cache::hex(&picture.paste()?.sha256)
            ),
            Edit::Text {
                rect,
                colour,
                size,
                text,
            } => {
                let size = match size {
                    clip::TextSize::Fill => "fill".to_string(),
                    clip::TextSize::Px(px) => format!("px={px}"),
                };
                format!(
                    "text {},{},{size},{}",
                    at(*rect),
                    colour_text(*colour),
                    escape_text(text)
                )
            }
        })
    }

    /// The edit a journal line names; a paste's picture comes from `paste` by its hash.
    pub fn parse(
        line: &str,
        paste: &mut dyn FnMut(&journal::Sha) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        let (word, rest) = line.split_once(' ').context("an edit with no fields")?;
        if word == "turn" {
            let quarters = rest
                .parse()
                .ok()
                .filter(|q| (1..=3).contains(q))
                .with_context(|| format!("'{rest}' is not a turn (1, 2 or 3 quarters)"))?;
            return Ok(Edit::Turn { quarters });
        }
        // The text is the last field and may hold commas.
        let fields: Vec<&str> = match word {
            "text" => rest.splitn(7, ',').collect(),
            _ => rest.split(',').collect(),
        };
        let number = |i: usize| -> Result<u32> {
            let text = fields.get(i).context("a field is missing")?;
            text.parse()
                .with_context(|| format!("'{text}' is not a whole number"))
        };
        let rect = [number(0)?, number(1)?, number(2)?, number(3)?];
        let count = match word {
            "crop" => 4,
            "pixelize" | "cut" => 5,
            "paste" | "text" => 7,
            other => bail!("unknown edit '{other}'"),
        };
        anyhow::ensure!(
            fields.len() == count,
            "a {word} line has {count} fields, not {}",
            fields.len()
        );
        Ok(match word {
            "crop" => Edit::Crop { rect },
            "pixelize" => Edit::Pixelize {
                rect,
                block: number(4)?,
            },
            "cut" => Edit::Cut {
                rect,
                fill: parse_colour(fields[4])?,
            },
            "paste" => {
                let fit = [clip::Fit::Stretch, clip::Fit::Fit, clip::Fit::OneToOne]
                    .into_iter()
                    .find(|f| f.name() == fields[4])
                    .with_context(|| format!("'{}' is not a way to paste", fields[4]))?;
                let sha = parse_sha(fields[6])?;
                let png = paste(&sha)?;
                let rgba = image::load_from_memory_with_format(&png, ImageFormat::Png)
                    .context("the pasted picture cannot be read")?
                    .to_rgba8();
                let picture = Picture::new(rgba);
                let kept = journal::Paste::new(png);
                anyhow::ensure!(
                    kept.sha256 == sha,
                    "the pasted picture is not the one named"
                );
                let _ = picture.png.set(kept);
                Edit::Paste {
                    rect,
                    fit,
                    background: parse_colour(fields[5])?,
                    picture,
                }
            }
            _ => Edit::Text {
                rect,
                colour: parse_colour(fields[4])?,
                size: match fields[5] {
                    "fill" => clip::TextSize::Fill,
                    px => clip::TextSize::Px(
                        px.strip_prefix("px=")
                            .and_then(|n| n.parse().ok())
                            .filter(|n: &f32| n.is_finite() && *n > 0.0)
                            .with_context(|| format!("'{px}' is not a text size"))?,
                    ),
                },
                text: unescape_text(fields[6])?,
            },
        })
    }
}

/// Where the picture is on the line of its edits, for the journal (07 §3): the operations
/// recorded from `first` on, how many are in effect (`at`, both counted from the session's
/// start) and where the file is (`base`). Undo and redo move `at`; an edit cuts the line at `at`
/// and adds itself. The journal holds `ops[base..at]`: replayed on the file, they give the
/// picture. Undo past the file, or an edit made there, leaves a picture that no operations on
/// the file make ([`Trail::edits`] `None`) until the next Save.
#[derive(Debug, Default)]
struct Trail {
    ops: Vec<Edit>,
    first: usize,
    at: usize,
    base: Option<usize>,
    /// Counts the edits that cut the line (dropped what Redo had): a [`Spot`] taken before one
    /// is no longer on the line.
    era: u64,
}

/// A place on the line of edits ([`Doc::spot`]): where the picture was when a Save took it, so
/// that the Save, once it landed — maybe found only later — makes that place the file's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    at: usize,
    era: u64,
}

impl Trail {
    fn opened() -> Self {
        Self {
            base: Some(0),
            ..Self::default()
        }
    }

    /// `at` has its operations recorded (it is not below `first`, nor past what was recorded).
    fn known(&self) -> bool {
        self.at >= self.first && self.at - self.first <= self.ops.len()
    }

    fn commit(&mut self, op: Edit) {
        if self.known() {
            if self.ops.len() > self.at - self.first {
                self.era += 1;
            }
            self.ops.truncate(self.at - self.first);
        } else {
            self.era += 1;
            self.ops.clear();
            self.first = self.at;
        }
        if self.base.is_some_and(|b| b > self.at || b < self.first) {
            self.base = None;
        }
        self.ops.push(op);
        self.at += 1;
    }

    fn undo(&mut self) {
        self.at = self.at.saturating_sub(1);
    }

    /// What Redo had goes, as an edit cuts it.
    fn cut(&mut self) {
        if self.known() && self.ops.len() > self.at - self.first {
            self.era += 1;
            self.ops.truncate(self.at - self.first);
        }
    }

    fn redo(&mut self) {
        self.at += 1;
    }

    /// The operations that make the picture from the file, when there are such.
    fn edits(&self) -> Option<&[Edit]> {
        let base = self.base?;
        if base < self.first || self.at < base || !self.known() {
            return None;
        }
        Some(&self.ops[base - self.first..self.at - self.first])
    }

    /// The picture is now the file (a Save landed): what led to it is not needed any more.
    fn rebase(&mut self) {
        self.rebase_to(self.spot());
    }

    fn spot(&self) -> Spot {
        Spot {
            at: self.at,
            era: self.era,
        }
    }

    /// The picture at `spot` is now the file. When that is the picture on screen, the file is a
    /// fresh start of the line there — also below what was recorded (a Save of a picture Undo
    /// took back past an earlier Save): the edits after it are journaled from it. Another spot
    /// still on the line keeps the operations after it; one no longer on the line (an edit cut
    /// it since), or never recorded, leaves no operations on the file.
    fn rebase_to(&mut self, spot: Spot) {
        if spot == self.spot() {
            if self.known() {
                self.ops.drain(..self.at - self.first);
            } else {
                self.ops.clear();
            }
            self.first = self.at;
            self.base = Some(self.at);
            return;
        }
        let on_line =
            spot.era == self.era && spot.at >= self.first && spot.at - self.first <= self.ops.len();
        if !on_line {
            self.base = None;
            return;
        }
        self.ops.drain(..spot.at - self.first);
        self.first = spot.at;
        self.base = Some(spot.at);
    }
}

fn animated(bytes: &[u8], format: ImageFormat) -> bool {
    match format {
        ImageFormat::Gif => image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .map(|d| d.into_frames().take(2).count() > 1)
            .unwrap_or(false),
        ImageFormat::Png => image::codecs::png::PngDecoder::new(Cursor::new(bytes))
            .and_then(|d| d.is_apng())
            .unwrap_or(false),
        ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
            .map(|d| d.has_animation())
            .unwrap_or(false),
        _ => false,
    }
}

/// Pages (IFDs) in a TIFF, counted up to `limit`: classic and BigTIFF, either byte order.
/// A chain that runs off the end of the data or loops stops the count there.
pub fn tiff_pages(bytes: &[u8], limit: usize) -> usize {
    let big = match bytes.get(..4) {
        Some(b"II*\0") | Some(b"MM\0*") => false,
        Some(b"II+\0") | Some(b"MM\0+") => true,
        _ => return 0,
    };
    let le = bytes[0] == b'I';
    let uint = |at: usize, len: usize| -> Option<u64> {
        let b = bytes.get(at..at.checked_add(len)?)?;
        Some(b.iter().enumerate().fold(0u64, |acc, (i, &v)| {
            let shift = if le { 8 * i } else { 8 * (len - 1 - i) };
            acc | (u64::from(v) << shift)
        }))
    };
    let (mut ifd, count_len, entry_len, next_len) = if big {
        (uint(8, 8), 8, 20, 8)
    } else {
        (uint(4, 4), 2, 12, 4)
    };
    let mut seen = Vec::new();
    while let Some(at) = ifd
        .filter(|&o| o != 0)
        .and_then(|o| usize::try_from(o).ok())
    {
        if seen.len() >= limit || seen.contains(&at) {
            break;
        }
        let Some(n) = uint(at, count_len).and_then(|n| usize::try_from(n).ok()) else {
            break;
        };
        seen.push(at);
        let next_at = n
            .checked_mul(entry_len)
            .and_then(|e| e.checked_add(at + count_len));
        ifd = next_at.and_then(|i| uint(i, next_len));
    }
    seen.len()
}

fn be16(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}

fn be32(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// PNG: `XMP` (iTXt `XML:com.adobe.xmp`) and text chunks (tEXt / zTXt / other iTXt).
fn png_foreign(b: &[u8]) -> Vec<String> {
    let (mut xmp, mut text) = (false, 0);
    let mut i = 8;
    while let (Some(len), Some(kind)) = (be32(b, i), b.get(i + 4..i + 8)) {
        let Some(data) = b.get(i + 8..(i + 8).saturating_add(len)) else {
            break;
        };
        match kind {
            b"iTXt" if data.starts_with(b"XML:com.adobe.xmp\0") => xmp = true,
            b"tEXt" | b"zTXt" | b"iTXt" => text += 1,
            b"IEND" => break,
            _ => {}
        }
        i += 12 + len;
    }
    let mut out = Vec::new();
    if xmp {
        out.push("XMP".to_string());
    }
    if text > 0 {
        out.push(plural(text, "text chunk"));
    }
    out
}

/// JPEG segments before the image data: XMP (APP1), IPTC (APP13), comments (COM).
fn jpeg_foreign(b: &[u8]) -> Vec<String> {
    let (mut xmp, mut iptc, mut comment) = (false, false, false);
    let mut i = 2;
    while b.get(i) == Some(&0xFF) {
        let Some(&marker) = b.get(i + 1) else { break };
        match marker {
            0xFF => {
                i += 1;
                continue;
            }
            0x01 | 0xD0..=0xD8 => {
                i += 2;
                continue;
            }
            0xD9 | 0xDA => break,
            _ => {}
        }
        let Some(len) = be16(b, i + 2) else { break };
        let data = b.get(i + 4..i + 2 + len).unwrap_or_default();
        match marker {
            0xE1 if data.starts_with(b"http://ns.adobe.com/xap/1.0/\0")
                || data.starts_with(b"http://ns.adobe.com/xmp/extension/\0") =>
            {
                xmp = true
            }
            0xED => iptc = true,
            0xFE => comment = true,
            _ => {}
        }
        i += 2 + len;
    }
    [(xmp, "XMP"), (iptc, "IPTC"), (comment, "comment")]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| name.to_string())
        .collect()
}

/// TIFF first-page tags sopen's encoder does not write: XMP (700), IPTC (33723), and the
/// description / artist / copyright text tags.
fn tiff_foreign(b: &[u8]) -> Vec<String> {
    let le = b.starts_with(b"II");
    let uint = |at: usize, len: usize| -> Option<usize> {
        let s = b.get(at..at.checked_add(len)?)?;
        Some(s.iter().enumerate().fold(0usize, |acc, (i, &v)| {
            let shift = if le { 8 * i } else { 8 * (len - 1 - i) };
            acc | (usize::from(v) << shift)
        }))
    };
    let big = matches!(b.get(..4), Some(b"II+\0") | Some(b"MM\0+"));
    let (ifd, count_len, entry_len) = if big {
        (uint(8, 8), 8, 20)
    } else {
        (uint(4, 4), 2, 12)
    };
    let mut tags = Vec::new();
    if let Some(at) = ifd {
        let n = uint(at, count_len).unwrap_or(0).min(4096);
        for k in 0..n {
            match uint(at + count_len + k * entry_len, 2) {
                Some(tag) => tags.push(tag),
                None => break,
            }
        }
    }
    let mut out = Vec::new();
    if tags.contains(&700) {
        out.push("XMP".to_string());
    }
    if tags.contains(&33723) {
        out.push("IPTC".to_string());
    }
    let text = tags
        .iter()
        .filter(|t| matches!(t, 270 | 315 | 33432))
        .count();
    if text > 0 {
        out.push(plural(text, "text tag"));
    }
    out
}

/// WebP RIFF chunks: XMP (`XMP `).
fn webp_foreign(b: &[u8]) -> Vec<String> {
    let mut i = 12;
    while let Some(kind) = b.get(i..i + 4) {
        let Some(len) = b
            .get(i + 4..i + 8)
            .map(|l| u32::from_le_bytes(l.try_into().unwrap()) as usize)
        else {
            break;
        };
        if kind == b"XMP " {
            return vec!["XMP".to_string()];
        }
        i += 8 + len + (len & 1);
    }
    Vec::new()
}

/// Metadata in the file that Save does not carry over. ICC profiles and Exif are carried
/// (where the format holds them); this names the rest, so nothing is lost silently.
pub fn foreign_metadata(bytes: &[u8], format: ImageFormat) -> Vec<String> {
    match format {
        ImageFormat::Png => png_foreign(bytes),
        ImageFormat::Jpeg => {
            let mut out = jpeg_foreign(bytes);
            // A Save of any edit but a turn alone writes the shown picture only (VW-orient).
            if orient::multi_image(bytes) {
                out.push("the other pictures (MPF — a gain map or a second picture)".to_string());
            }
            out
        }
        ImageFormat::Tiff => tiff_foreign(bytes),
        ImageFormat::WebP => webp_foreign(bytes),
        _ => Vec::new(),
    }
}

fn format_name(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::WebP => "WebP",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::Gif => "GIF",
        _ => "image",
    }
}

/// The width and height an encoded image says it has, from its header alone (nothing is
/// decoded): what a preview checks against its budget before decoding (02 §4.3).
pub fn dimensions(bytes: &[u8]) -> Result<(u32, u32)> {
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .context("cannot read the image")?
        .into_dimensions()
        .context("cannot read the image's size")
}

/// The encoded bytes as a decoder reads them, asking `check` before every read: a decode stops
/// at its next read once `check` says to (a cancel, a preview's deadline). Decoders that read as
/// they decode (PNG, GIF, BMP, TIFF) stop in the middle of the image; one that takes its input
/// whole first stops before it decodes.
struct Checked<'a> {
    inner: Cursor<&'a [u8]>,
    check: &'a dyn Fn() -> Result<()>,
}

impl Checked<'_> {
    fn asked(&self) -> std::io::Result<()> {
        (self.check)().map_err(|e| std::io::Error::other(format!("{e:#}")))
    }
}

impl std::io::Read for Checked<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.asked()?;
        self.inner.read(buf)
    }
}

impl std::io::BufRead for Checked<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.asked()?;
        self.inner.fill_buf()
    }

    fn consume(&mut self, n: usize) {
        self.inner.consume(n);
    }
}

impl std::io::Seek for Checked<'_> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

/// What a decode asks before it takes memory for the pixels ([`Doc::decode_asking`]): the
/// bytes it needs and the image's size as stored.
pub type Allow<'a> = &'a dyn Fn(u64, (u32, u32)) -> Result<()>;

#[cfg(test)]
thread_local! {
    static DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests: images decoded on this thread so far.
#[cfg(test)]
pub(crate) fn decodes() -> usize {
    DECODES.with(std::cell::Cell::get)
}

/// The longest side of the picture a preview shows ([`fitted`]): a side of the browser on a
/// large screen, at two pixels a point.
pub const PREVIEW_SIDE: u32 = 2048;

/// The picture a preview shows, made where the preview is prepared (off the window's thread):
/// the image scaled down to fit [`PREVIEW_SIDE`] — `None` when it already fits (it is shown as
/// it is). A 64-megapixel image made into a texture on the window's thread took over a second
/// (E3).
pub fn fitted(doc: &Doc) -> Option<image::RgbaImage> {
    let (w, h) = doc.size();
    (w > PREVIEW_SIDE || h > PREVIEW_SIDE)
        .then(|| doc.img.thumbnail(PREVIEW_SIDE, PREVIEW_SIDE).to_rgba8())
}

impl Doc {
    /// Decodes `bytes` (format by content, not by name), applies the Exif orientation and keeps
    /// the ICC profile and Exif for the save.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Self::decode_checked(bytes, &|| Ok(()))
    }

    /// [`Doc::decode`], asking `check` before every read of the decoder and after the decode:
    /// its error stops the decode and is the error returned (a cancel, a preview's deadline).
    pub fn decode_checked(bytes: &[u8], check: &dyn Fn() -> Result<()>) -> Result<Self> {
        let decoded = Self::decode_from(bytes, check, None, probe::BUDGET);
        // A decode cut short by `check` fails with an I/O error: `check`'s own is the reason.
        check()?;
        decoded
    }

    /// [`Doc::decode_checked`], asking `allow` once the decoder has read the header and before
    /// any memory is reserved for the pixels (06 §7.3): the bytes the decode needs and the
    /// image's size as stored. Its error stops the decode and is the error returned.
    pub fn decode_asking(
        bytes: &[u8],
        check: &dyn Fn() -> Result<()>,
        allow: Allow,
    ) -> Result<Self> {
        let decoded = Self::decode_from(bytes, check, Some(allow), probe::BUDGET);
        // As in `decode_checked`.
        check()?;
        decoded
    }

    /// `limit`: the image crate's allocation limit for this decode — its own default, 512 MiB
    /// ([`probe::BUDGET`]), everywhere but in tests. A decode `allow` let through is not held
    /// to it; one nobody was asked about is.
    fn decode_from(
        bytes: &[u8],
        check: &dyn Fn() -> Result<()>,
        allow: Option<Allow>,
        limit: u64,
    ) -> Result<Self> {
        #[cfg(test)]
        DECODES.with(|n| n.set(n.get() + 1));
        let checked = Checked {
            inner: Cursor::new(bytes),
            check,
        };
        let mut reader = ImageReader::new(checked)
            .with_guessed_format()
            .context("cannot read the image")?;
        let format = reader
            .format()
            .context("not an image format sopen can read")?;
        if !probe::supported(format) {
            bail!("{format:?} images are not supported");
        }
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(limit);
        reader.limits(limits.clone());
        let mut decoder = reader.into_decoder().context("cannot decode the image")?;
        let mut lost = Vec::new();
        let icc = decoder.icc_profile().unwrap_or_else(|e| {
            lost.push(format!("ICC profile not kept: cannot read it ({e})"));
            None
        });
        let mut exif = decoder.exif_metadata().unwrap_or_else(|e| {
            lost.push(format!("Exif not kept: cannot read it ({e})"));
            None
        });
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        if let Some(allow) = allow {
            let need = decoder.total_bytes();
            allow(need, decoder.dimensions())?;
            if need > limit {
                // Continued (06 §7.3): the image crate's own allocation limit — 512 MiB, which
                // the TIFF decoder holds its buffers to ("Memory limit exceeded" on a 14000²
                // page) — would refuse what was just allowed. It becomes the decode and that
                // much again for what a decoder needs beside it. A decode nobody was asked
                // about keeps the crate's limit, as before.
                limits.max_alloc = Some(need.saturating_add(limit));
                decoder
                    .set_limits(limits)
                    .context("cannot decode the image")?;
            }
        }
        // The buffer is reserved first: `DynamicImage::from_decoder` allocates with no check.
        let mut img = probe::decode_reserved(decoder)?;
        img.apply_orientation(orientation);
        if let Some(chunk) = exif.as_mut() {
            let reset = image::metadata::Orientation::remove_from_exif_chunk(chunk);
            if reset.is_none() && orientation != image::metadata::Orientation::NoTransforms {
                // Writing it back would rotate the (already upright) pixels a second time.
                exif = None;
                lost.push("Exif not kept: its orientation tag could not be reset".to_string());
            }
        }
        // What this format's encoder would refuse to carry, learnt on a 1×1 image now — before
        // the owner edits anything.
        let probe_img = DynamicImage::ImageRgba8(image::RgbaImage::new(1, 1));
        if let Ok(trial) = encode(&probe_img, format, icc.clone(), exif.clone()) {
            lost.extend(trial.not_kept);
        }
        let foreign = foreign_metadata(bytes, format);
        let pages = if format == ImageFormat::Tiff {
            tiff_pages(bytes, 1000)
        } else {
            1
        };
        let read_only = if animated(bytes, format) {
            Some(format!(
                "animated {}, first frame shown; saving would drop the animation",
                format_name(format)
            ))
        } else if pages > 1 {
            Some(format!(
                "multi-page TIFF ({pages} pages), first page shown; saving would drop the others"
            ))
        } else {
            None
        };
        // A turn alone is written into these bytes' orientation tag (VW-orient).
        let source = matches!(format, ImageFormat::Jpeg | ImageFormat::Tiff)
            .then(|| Arc::new(bytes.to_vec()));
        Ok(Self {
            img,
            format,
            icc,
            exif,
            read_only,
            foreign,
            lost,
            undo: Vec::new(),
            redo: Vec::new(),
            shape: Shape::FILE,
            source,
            shown_turn: 0,
            unknown: false,
            rev: 0,
            saved_rev: 0,
            copied_rev: 0,
            trail: Trail::opened(),
        })
    }

    /// "Save will not keep: XMP, 2 text chunks; ICC profile not kept: …", or `None` when Save
    /// keeps everything sopen read. Shown when the image opens.
    pub fn not_kept_line(&self) -> Option<String> {
        // A turn alone, written into the orientation tag, loses nothing.
        if self.tag_route().is_some() {
            return None;
        }
        let mut parts = Vec::new();
        if !self.foreign.is_empty() {
            parts.push(format!("Save will not keep: {}", self.foreign.join(", ")));
        }
        parts.extend(self.lost.iter().cloned());
        (!parts.is_empty()).then(|| parts.join("; "))
    }

    /// An encoder for the current image that runs anywhere (the window runs it on a worker
    /// thread): same format and metadata, and the notes about what the result does not keep.
    pub fn encoder(&self) -> impl FnOnce() -> Result<Encoded> + Send + 'static {
        self.save_encoder().0
    }

    /// The file's bytes and where their orientation tag is, when the picture is the file turned
    /// and nothing else, and its format turns by the tag (JPEG, TIFF): what Save writes then —
    /// those bytes with the tag turned, nothing re-encoded (VW-orient, research's B rows).
    fn tag_route(&self) -> Option<(Arc<Vec<u8>>, orient::Tagged)> {
        if !self.shape.pure || self.shape.turned == 0 || self.read_only.is_some() {
            return None;
        }
        let source = self.source.clone()?;
        let tagged = orient::tagged(&source, self.format)?;
        Some((source, tagged))
    }

    /// [`Doc::encoder`], and where its output is left for [`Doc::landed`] (a JPEG's or a TIFF's:
    /// the next turn alone is written into those bytes, once they are the file's).
    pub(super) fn save_encoder(
        &self,
    ) -> (impl FnOnce() -> Result<Encoded> + Send + 'static, Landing) {
        let landing = Landing::default();
        let left = landing.clone();
        let keeps = self.source.is_some();
        let tag = self.tag_route().map(|(source, at)| {
            let value = orient::turned(at.value, self.shape.turned);
            (source, at, value)
        });
        // A turn alone of a JPEG holding more images (MPF) that the tag cannot take: turning
        // the pixels would drop the others — refused, never re-encoded.
        let multi = tag.is_none()
            && self.shape.pure
            && self.shape.turned != 0
            && self.format == ImageFormat::Jpeg
            && self.source.as_ref().is_some_and(|s| orient::multi_image(s));
        let (img, format) = (self.img.clone(), self.format);
        let (icc, exif) = (self.icc.clone(), self.exif.clone());
        let mut carried = Vec::new();
        // A turn alone that a JPEG's or a TIFF's tag cannot take (LONG, BigTIFF, two of them,
        // its bytes not known since a Save): the pixels turn, and the result says so.
        let pure_turn = self.shape.pure && self.shape.turned != 0 && self.read_only.is_none();
        let tag_format = matches!(format, ImageFormat::Jpeg | ImageFormat::Tiff);
        if tag.is_none() && !multi && pure_turn && tag_format {
            carried.push(TURNED_PIXELS.to_string());
        }
        if !self.foreign.is_empty() {
            carried.push(format!("not kept: {}", self.foreign.join(", ")));
        }
        // Read failures; encoder refusals come from the real encode below.
        carried.extend(
            self.lost
                .iter()
                .filter(|l| l.contains("cannot read") || l.contains("could not be reset"))
                .cloned(),
        );
        let read_only = self.read_only.clone();
        let encoder = move || {
            if let Some(reason) = read_only {
                bail!("read-only — {reason}");
            }
            if multi {
                bail!("{MULTI_IMAGE}");
            }
            let mut fell_back = None;
            if let Some((source, at, value)) = tag {
                // Read back before anything is written: the tag the crate reads is the one
                // meant, on the file as it was too — else the pixels are turned, and said.
                let tagged = orient::write(&source, at, value).filter(|bytes| {
                    orientation_of(&source) == image::metadata::Orientation::from_exif(at.value)
                        && orientation_of(bytes) == image::metadata::Orientation::from_exif(value)
                });
                match tagged {
                    Some(bytes) => {
                        if keeps {
                            let _ = left.set(Arc::new(bytes.clone()));
                        }
                        return Ok(Encoded::plain(bytes));
                    }
                    None if at.multi() => bail!("{MULTI_IMAGE}"),
                    None => fell_back = Some(TURNED_PIXELS.to_string()),
                }
            }
            let mut out = encode(&img, format, icc, exif)?;
            // The pixels as they are, upright: whatever orientation the file had is reset (an
            // exit code is not proof — the bytes are read back).
            let reads = orientation_of(&out.bytes);
            if reads.is_some_and(|o| o != image::metadata::Orientation::NoTransforms) {
                bail!(
                    "the {} would show turned ({reads:?}): not written",
                    format_name(format)
                );
            }
            if keeps {
                let _ = left.set(Arc::new(out.bytes.clone()));
            }
            carried.extend(fell_back);
            carried.append(&mut out.not_kept);
            out.not_kept = carried;
            Ok(out)
        };
        (encoder, landing)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.img.width(), self.img.height())
    }

    /// The state differs from the original file (what Save would write): not the file's own
    /// picture — turned back to it (R then L, four R) is the file's again.
    pub fn dirty(&self) -> bool {
        self.rev != self.saved_rev && (self.shape != Shape::FILE || self.unknown)
    }

    /// The picture's turn from the file's, in quarters clockwise (0–3; VW-orient) — a read-only
    /// picture's on screen too.
    pub fn turned(&self) -> u8 {
        (self.shape.turned + self.shown_turn) % 4
    }

    /// What the picture on screen is drawn from: a new value whenever its pixels change (an
    /// edit, Undo, Redo, a read-only picture's turn).
    pub fn look(&self) -> u64 {
        self.rev.wrapping_mul(4) | u64::from(self.shown_turn)
    }

    /// The file is now the picture at the history step `here` says — the one on screen (`true`)
    /// or one not known (`false`): how every step stands to it.
    fn reshape(&mut self, here: bool) {
        let now = self.shape;
        for (_, shape) in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            match here {
                true => {
                    shape.turned = (shape.turned + 4 - now.turned) % 4;
                    shape.pure &= now.pure;
                }
                false => shape.pure = false,
            }
        }
        self.shape = match here {
            true => Shape::FILE,
            false => Shape { pure: false, ..now },
        };
        // The bytes written are not known here: [`Doc::landed`] gives them.
        self.source = None;
    }

    /// A Save whose outcome is unknown may have landed (07 §3.1): no picture on the line is known
    /// to be the file's until it is found — Undo back to the opened picture is not clean. The
    /// line of edits, the shapes and the file's bytes stay as they were: the journal keeps the
    /// edits against the file as before, and the next Save — which reconciles that one first —
    /// writes a turn into the tag as before.
    pub fn file_unknown(&mut self) {
        self.unknown = true;
    }

    /// That Save is known not to have landed (its record went): the file is what it was.
    pub fn file_known(&mut self) {
        self.unknown = false;
    }

    /// A Save of the picture on screen landed, its encoder's output left in `landing`
    /// ([`Doc::save_encoder`]): those bytes are the file's now — what the next turn alone is
    /// written into.
    pub(super) fn landed(&mut self, landing: &Landing) {
        if self.shape == Shape::FILE {
            self.source = landing.get().cloned();
        }
    }

    /// The file's bytes are `original` (the window's [`ImageFile`] holds them): the copy the
    /// decode kept for a turn's tag is let go for them, so they are in memory once.
    pub(super) fn share_source(&mut self, original: &Arc<Vec<u8>>) {
        if self.source.as_ref().is_some_and(|s| s == original) {
            self.source = Some(original.clone());
        }
    }

    /// The state is written nowhere — neither the original nor a Save copy (the close prompt).
    pub fn unsaved(&self) -> bool {
        self.dirty() && self.rev != self.copied_rev
    }

    pub fn mark_copied(&mut self, rev: u64) {
        self.copied_rev = rev;
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// The file now holds revision `rev` (a Save landed). When that is the picture on screen,
    /// the journal's edits start again from it ([`Doc::journal_edits`]); any other revision
    /// leaves no edits the journal can write on the file.
    pub fn mark_saved(&mut self, rev: u64) {
        self.saved_rev = rev;
        self.unknown = false;
        self.reshape(rev == self.rev);
        if rev == self.rev {
            self.trail.rebase();
        } else {
            self.trail.base = None;
        }
    }

    /// The file changed to a picture this window cannot place on its line of edits: no
    /// operations on it make the picture (the journal says `NOT kept` until the next Save).
    pub fn unbase(&mut self) {
        self.trail.base = None;
        self.unknown = false;
        self.reshape(false);
    }

    /// Where the picture is on the line of its edits, for a Save to take ([`Doc::mark_saved_at`]).
    pub fn spot(&self) -> Spot {
        self.trail.spot()
    }

    /// A Save of revision `rev`, taken at `spot`, landed: the file is that picture now, and the
    /// journal's operations start from there — also when the landing is found only later and
    /// the picture has moved on since.
    pub fn mark_saved_at(&mut self, rev: u64, spot: Spot) {
        self.saved_rev = rev;
        self.unknown = false;
        self.reshape(rev == self.rev && spot == self.trail.spot());
        self.trail.rebase_to(spot);
    }

    /// The operations that, replayed on the file as opened or last saved, give the picture on
    /// screen: what the journal keeps (07 §3). `None` when no operations do — Undo went past
    /// the last Save, or an edit was made there.
    pub fn journal_edits(&self) -> Option<&[Edit]> {
        self.trail.edits()
    }

    /// Replays a journal's `edits` (one [`Edit::line`] each) on this picture, as the edits
    /// that made them were: each its own undo step. Every line is read, every pasted picture
    /// fetched from `paste` by its hash, and every edit checked against the picture as the ones
    /// before it leave it, before anything is applied: an error leaves the picture as it was.
    /// Returns how many were applied.
    pub fn replay(
        &mut self,
        edits: &str,
        paste: &mut dyn FnMut(&journal::Sha) -> Result<Vec<u8>>,
        hangul: Option<&Face>,
    ) -> Result<usize> {
        let ops: Vec<Edit> = edits
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| Edit::parse(l, paste).with_context(|| format!("cannot read the edit '{l}'")))
            .collect::<Result<_>>()?;
        self.editable()?;
        let mut size = self.size();
        for (n, op) in ops.iter().enumerate() {
            size = op
                .fits(size)
                .with_context(|| format!("edit {} of {} cannot be replayed", n + 1, ops.len()))?;
        }
        for (n, op) in ops.iter().enumerate() {
            if let Err(e) = self.apply(op, hangul) {
                // Checked above, so not expected: what was applied is taken back.
                for _ in 0..n {
                    self.undo();
                }
                return Err(e.context(format!("edit {} of {} was not replayed", n + 1, ops.len())));
            }
        }
        Ok(ops.len())
    }

    /// Applies one recorded edit, as the window's own did.
    pub fn apply(&mut self, edit: &Edit, hangul: Option<&Face>) -> Result<()> {
        match edit {
            Edit::Crop { rect } => self.crop(*rect).map(drop),
            Edit::Pixelize { rect, block } => self.pixelize(*rect, *block).map(drop),
            Edit::Cut { rect, fill } => self.cut(Some(*rect), *fill).map(drop),
            Edit::Paste {
                rect,
                fit,
                background,
                picture,
            } => self
                .paste_kept(Some(*rect), picture.clone(), *fit, *background)
                .map(drop),
            Edit::Text {
                rect,
                colour,
                size,
                text,
            } => self
                .text_sized(*rect, *size, text, *colour, hangul)
                .map(drop),
            Edit::Turn { quarters } => self.turn(*quarters).map(drop),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn editable(&self) -> Result<()> {
        match &self.read_only {
            Some(reason) => bail!("read-only — {reason}"),
            None => Ok(()),
        }
    }

    fn check_rect(&self, [x, y, w, h]: [u32; 4]) -> Result<()> {
        let (iw, ih) = self.size();
        if w == 0 || h == 0 || x.saturating_add(w) > iw || y.saturating_add(h) > ih {
            bail!("rectangle {x},{y} {w}×{h} is outside the {iw}×{ih} image");
        }
        Ok(())
    }

    fn commit(&mut self, next: DynamicImage, op: Edit) {
        let shape = match op {
            Edit::Turn { quarters } => Shape {
                turned: (self.shape.turned + quarters) % 4,
                ..self.shape
            },
            _ => Shape {
                pure: false,
                ..self.shape
            },
        };
        self.trail.commit(op);
        let prev = std::mem::replace(&mut self.img, next);
        self.undo
            .push((prev, std::mem::replace(&mut self.shape, shape)));
        self.redo.clear();
        let mut bytes: usize = self.undo.iter().map(|(i, _)| i.as_bytes().len()).sum();
        while self.undo.len() > HISTORY_STEPS || (bytes > HISTORY_BYTES && self.undo.len() > 1) {
            bytes -= self.undo.remove(0).0.as_bytes().len();
        }
        self.rev += 1;
    }

    /// Turns the picture `quarters` quarters clockwise (`R` 1, `L` 3; VW-orient): exact, one
    /// undo step. A read-only picture turns on screen only (owner message 36: a turn is always
    /// possible in a viewer) — nothing of it saved.
    pub fn turn(&mut self, quarters: u8) -> Result<String> {
        let q = quarters % 4;
        anyhow::ensure!(q != 0, "a turn of {quarters} quarters");
        let next = turned_pixels(&self.img, q);
        let words = match q {
            1 => "turned 90° clockwise",
            2 => "turned 180°",
            _ => "turned 90° counter-clockwise",
        };
        if let Some(reason) = &self.read_only {
            let line = format!("{words}, on screen only — read-only: {reason}");
            self.img = next;
            self.shown_turn = (self.shown_turn + q) % 4;
            return Ok(line);
        }
        self.commit(next, Edit::Turn { quarters: q });
        Ok(words.to_string())
    }

    pub fn crop(&mut self, rect: [u32; 4]) -> Result<String> {
        self.editable()?;
        self.check_rect(rect)?;
        let [x, y, w, h] = rect;
        let next = self.img.crop_imm(x, y, w, h);
        self.commit(next, Edit::Crop { rect });
        Ok(format!("cropped to {w}×{h}"))
    }

    pub fn pixelize(&mut self, rect: [u32; 4], block: u32) -> Result<String> {
        self.editable()?;
        self.check_rect(rect)?;
        let mut next = self.img.clone();
        pixelize(&mut next, rect, block);
        self.commit(next, Edit::Pixelize { rect, block });
        Ok(format!(
            "pixelized {}×{} with {}px blocks",
            rect[2],
            rect[3],
            block.max(1)
        ))
    }

    /// The pixels of `rect` — the whole image when `None` — as 8-bit RGBA, for the clipboard.
    /// Reads only, so a read-only image can be copied too.
    pub fn copy(&self, rect: Option<[u32; 4]>) -> Result<image::RgbaImage> {
        let [x, y, w, h] = match rect {
            Some(rect) => {
                self.check_rect(rect)?;
                rect
            }
            None => {
                let (w, h) = self.size();
                [0, 0, w, h]
            }
        };
        Ok(self.img.crop_imm(x, y, w, h).to_rgba8())
    }

    /// Cut: the pixels of `rect` (returned, for the clipboard), and `rect` left in
    /// `background`. One undo step.
    pub fn cut(
        &mut self,
        rect: Option<[u32; 4]>,
        background: clip::Colour,
    ) -> Result<(image::RgbaImage, String)> {
        self.editable()?;
        let rect = rect.context("draw a rectangle first")?;
        let cut = self.copy(Some(rect))?;
        let mut next = self.img.clone();
        clip::fill(&mut next, rect, background);
        let fill = background;
        self.commit(next, Edit::Cut { rect, fill });
        Ok((cut, format!("cut {}×{}", rect[2], rect[3])))
    }

    /// Paste a picture into `rect` as `fit` says (see [`clip::place`]); without a rectangle,
    /// unscaled at the top-left, cut off at the image's edges. Returns the status line and
    /// the area the picture covers (the selection after a paste without one). One undo step.
    pub fn paste_image(
        &mut self,
        rect: Option<[u32; 4]>,
        picture: &image::RgbaImage,
        fit: clip::Fit,
        background: clip::Colour,
    ) -> Result<(String, [u32; 4])> {
        self.editable()?;
        let (pw, ph) = picture.dimensions();
        if pw == 0 || ph == 0 {
            bail!("the clipboard image is empty");
        }
        if let Some(rect) = rect {
            self.check_rect(rect)?;
        }
        self.paste_kept(rect, Picture::new(picture.clone()), fit, background)
    }

    /// [`Doc::paste_image`] of a picture the journal keeps.
    fn paste_kept(
        &mut self,
        rect: Option<[u32; 4]>,
        picture: Arc<Picture>,
        fit: clip::Fit,
        background: clip::Colour,
    ) -> Result<(String, [u32; 4])> {
        self.editable()?;
        let (pw, ph) = picture.rgba.dimensions();
        if pw == 0 || ph == 0 {
            bail!("the clipboard image is empty");
        }
        let (rect, fit) = match rect {
            Some(rect) => {
                self.check_rect(rect)?;
                (rect, fit)
            }
            None => {
                let (w, h) = self.size();
                ([0, 0, w, h], clip::Fit::OneToOne)
            }
        };
        let mut next = self.img.clone();
        let at = clip::place(&mut next, rect, &picture.rgba, fit, background);
        let op = Edit::Paste {
            rect,
            fit,
            background,
            picture,
        };
        self.commit(next, op);
        let line = format!(
            "pasted image {pw}×{ph} → {}×{} ({})",
            at[2],
            at[3],
            fit.name()
        );
        Ok((line, at))
    }

    /// Paste text into `rect`, wrapped to its width and sized to fill it, in `colour`; without
    /// a rectangle, at the top-left in letters a tenth of the image's height (at least 12 px),
    /// wrapped to the image's width. Drawn in `hangul` (an installed font with Hangul, if there
    /// is one), then egui's built-in font. Returns the status line and the text's block (the
    /// selection after a paste without a rectangle). One undo step.
    pub fn paste_text(
        &mut self,
        rect: Option<[u32; 4]>,
        text: &str,
        colour: clip::Colour,
        hangul: Option<&Face>,
    ) -> Result<(String, [u32; 4])> {
        self.editable()?;
        if text.trim().is_empty() {
            bail!("the clipboard text is blank");
        }
        let (rect, size) = match rect {
            Some(rect) => {
                self.check_rect(rect)?;
                (rect, clip::TextSize::Fill)
            }
            None => {
                let (w, h) = self.size();
                let px = (h as f32 / 10.0).max(12.0);
                ([0, 0, w, h], clip::TextSize::Px(px))
            }
        };
        self.text_sized(rect, size, text, colour, hangul)
    }

    /// [`Doc::paste_text`] into `rect` at `size`, as the journal keeps it.
    fn text_sized(
        &mut self,
        rect: [u32; 4],
        size: clip::TextSize,
        text: &str,
        colour: clip::Colour,
        hangul: Option<&Face>,
    ) -> Result<(String, [u32; 4])> {
        self.editable()?;
        if text.trim().is_empty() {
            bail!("the clipboard text is blank");
        }
        self.check_rect(rect)?;
        let faces: Vec<&Face> = hangul.into_iter().chain([fonts::fallback()]).collect();
        let mut next = self.img.clone();
        let drawn = clip::draw_text(&mut next, rect, text, colour, &faces, size);
        let op = Edit::Text {
            rect,
            colour,
            size,
            text: text.to_string(),
        };
        self.commit(next, op);
        // Counted as drawn: composed (a decomposed Korean syllable is one character, not three).
        let mut line = format!("pasted text ({} chars)", clip::composed(text).count());
        match (drawn.missing, hangul.is_some()) {
            (0, _) => {}
            (_, false) => line.push_str(" · no Hangul font found, so Hangul may not render"),
            (n, true) => line.push_str(&format!(
                " · {} without a glyph in any font found",
                plural(n, "character")
            )),
        }
        Ok((line, drawn.area))
    }

    pub fn undo(&mut self) -> bool {
        // A read-only picture's turn on screen is not on the line: nothing moves under it.
        if self.read_only.is_some() {
            return false;
        }
        let Some((prev, shape)) = self.undo.pop() else {
            return false;
        };
        let shape = std::mem::replace(&mut self.shape, shape);
        self.redo
            .push((std::mem::replace(&mut self.img, prev), shape));
        self.trail.undo();
        self.rev += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.read_only.is_some() {
            return false;
        }
        let Some((next, shape)) = self.redo.pop() else {
            return false;
        };
        let shape = std::mem::replace(&mut self.shape, shape);
        self.undo
            .push((std::mem::replace(&mut self.img, next), shape));
        self.trail.redo();
        self.rev += 1;
        true
    }

    /// Its edits dropped, the window living on (M40-esc: the browser's preview of its file after
    /// the close prompt's Discard): Undo back to the file's picture, where the line of edits still
    /// holds it, and what Redo had goes — nothing decoded, nothing read. Whether it got there; a
    /// line that does not reach the file (its history's bound, a Save of unknown outcome) is
    /// left as it was.
    pub fn back_to_file(&mut self) -> bool {
        let on_line = self.undo.iter().any(|(_, shape)| *shape == Shape::FILE);
        let reaches = self.shape == Shape::FILE || on_line;
        if self.unknown || self.read_only.is_some() || !reaches {
            return false;
        }
        while self.shape != Shape::FILE && self.undo() {}
        self.redo.clear();
        self.trail.cut();
        true
    }

    /// The current image encoded like the original: same format, PNG/WebP/BMP/TIFF lossless,
    /// JPEG quality 95, ICC profile and Exif kept where the format carries them.
    pub fn encode(&self) -> Result<Encoded> {
        self.editable()?;
        self.encoder()()
    }
}

/// Why a turn alone of a JPEG holding more images than the one shown (MPF: an Ultra HDR gain
/// map, an MPO's second picture) was not saved: its tag could not be written with their entries
/// mended and read back whole, and turning its pixels would drop them.
const MULTI_IMAGE: &str = "not saved: this JPEG holds more images than the one shown (MPF — a \
     gain map or a second picture), and the turn could not be written into its orientation tag \
     with them kept whole; turning its pixels would drop them, so nothing was written";

/// What a Save of a turn alone says when the file's orientation tag could not take it.
const TURNED_PIXELS: &str =
    "the turn could not be written as the orientation tag: the pixels were turned and re-encoded";

/// Where a finished Save's encoder left the bytes it made ([`Doc::save_encoder`]).
pub(super) type Landing = Arc<std::sync::OnceLock<Arc<Vec<u8>>>>;

/// The picture turned `quarters` quarters clockwise: exact, every pixel moved, none changed.
fn turned_pixels(img: &DynamicImage, quarters: u8) -> DynamicImage {
    match quarters % 4 {
        1 => img.rotate90(),
        2 => img.rotate180(),
        3 => img.rotate270(),
        _ => img.clone(),
    }
}

/// The orientation the image crate reads in `bytes` (`None`: a format with none, or bytes it
/// does not read).
fn orientation_of(bytes: &[u8]) -> Option<image::metadata::Orientation> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    decoder.orientation().ok()
}

/// The pixels converted to what `format`'s encoder accepts, keeping bit depth and alpha where
/// the format can hold them.
fn encodable(img: &DynamicImage, format: ImageFormat) -> DynamicImage {
    use image::ColorType as C;
    let color = img.color();
    let gray = matches!(color, C::L8 | C::L16 | C::La8 | C::La16);
    let alpha = color.has_alpha();
    match format {
        ImageFormat::Jpeg if gray => DynamicImage::ImageLuma8(img.to_luma8()),
        ImageFormat::Jpeg => DynamicImage::ImageRgb8(img.to_rgb8()),
        ImageFormat::Png => match color {
            C::Rgb32F => DynamicImage::ImageRgb16(img.to_rgb16()),
            C::Rgba32F => DynamicImage::ImageRgba16(img.to_rgba16()),
            _ => img.clone(),
        },
        ImageFormat::Tiff => match color {
            C::La8 => DynamicImage::ImageRgba8(img.to_rgba8()),
            C::La16 => DynamicImage::ImageRgba16(img.to_rgba16()),
            _ => img.clone(),
        },
        ImageFormat::Bmp => match (gray, alpha) {
            (true, false) => DynamicImage::ImageLuma8(img.to_luma8()),
            (true, true) => DynamicImage::ImageLumaA8(img.to_luma_alpha8()),
            (false, false) => DynamicImage::ImageRgb8(img.to_rgb8()),
            (false, true) => DynamicImage::ImageRgba8(img.to_rgba8()),
        },
        ImageFormat::WebP if alpha => DynamicImage::ImageRgba8(img.to_rgba8()),
        ImageFormat::WebP => DynamicImage::ImageRgb8(img.to_rgb8()),
        _ => DynamicImage::ImageRgba8(img.to_rgba8()),
    }
}

/// Encoded bytes, and what the encoder did not carry (one sentence each).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub not_kept: Vec<String>,
}

impl Encoded {
    /// Bytes with nothing to report.
    pub fn plain(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            not_kept: Vec::new(),
        }
    }
}

pub fn encode(
    img: &DynamicImage,
    format: ImageFormat,
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
) -> Result<Encoded> {
    use image::codecs::{bmp, gif, jpeg, png, tiff, webp};
    fn with_meta(
        mut enc: impl ImageEncoder,
        img: &DynamicImage,
        icc: Option<Vec<u8>>,
        exif: Option<Vec<u8>>,
        not_kept: &mut Vec<String>,
    ) -> image::ImageResult<()> {
        // The save goes on without what the encoder refuses — and says so.
        if let Some(icc) = icc {
            if let Err(e) = enc.set_icc_profile(icc) {
                not_kept.push(format!("ICC profile not kept: {e}"));
            }
        }
        if let Some(exif) = exif {
            if let Err(e) = enc.set_exif_metadata(exif) {
                not_kept.push(format!("Exif not kept: {e}"));
            }
        }
        img.write_with_encoder(enc)
    }
    let img = encodable(img, format);
    let mut out = Vec::new();
    let mut not_kept = Vec::new();
    let nk = &mut not_kept;
    let written = match format {
        ImageFormat::Png => with_meta(png::PngEncoder::new(&mut out), &img, icc, exif, nk),
        ImageFormat::Jpeg => with_meta(
            jpeg::JpegEncoder::new_with_quality(&mut out, 95),
            &img,
            icc,
            exif,
            nk,
        ),
        ImageFormat::WebP => with_meta(
            webp::WebPEncoder::new_lossless(&mut out),
            &img,
            icc,
            exif,
            nk,
        ),
        ImageFormat::Bmp => with_meta(bmp::BmpEncoder::new(&mut out), &img, icc, exif, nk),
        ImageFormat::Tiff => {
            let mut cursor = Cursor::new(Vec::new());
            with_meta(tiff::TiffEncoder::new(&mut cursor), &img, icc, exif, nk)
                .map(|()| out = cursor.into_inner())
        }
        // GIF holds 256 colours per frame: pixelized areas are quantised by the encoder.
        ImageFormat::Gif => {
            if icc.is_some() {
                nk.push("ICC profile not kept: the GIF encoder writes none".to_string());
            }
            if exif.is_some() {
                nk.push("Exif not kept: the GIF encoder writes none".to_string());
            }
            gif::GifEncoder::new(&mut out).encode_frame(image::Frame::new(img.to_rgba8()))
        }
        other => return Err(anyhow!("cannot save {other:?} images")),
    };
    written.with_context(|| format!("cannot encode the {}", format_name(format)))?;
    Ok(Encoded {
        bytes: out,
        not_kept,
    })
}

/// Replaces every `block`×`block` cell of `rect` with its mean colour (cells at the right and
/// bottom edges are clipped to the rectangle). Works on the image's own pixel type, so 16-bit
/// and float images keep their precision.
pub fn pixelize(img: &mut DynamicImage, rect: [u32; 4], block: u32) {
    macro_rules! each {
        ($($variant:ident),*) => {
            match img {
                $(DynamicImage::$variant(buf) => pixelize_buf(buf, rect, block),)*
                other => {
                    let mut rgba = other.to_rgba8();
                    pixelize_buf(&mut rgba, rect, block);
                    *other = DynamicImage::ImageRgba8(rgba);
                }
            }
        };
    }
    each!(
        ImageLuma8,
        ImageLumaA8,
        ImageRgb8,
        ImageRgba8,
        ImageLuma16,
        ImageLumaA16,
        ImageRgb16,
        ImageRgba16,
        ImageRgb32F,
        ImageRgba32F
    );
}

fn pixelize_buf<P: Pixel>(buf: &mut ImageBuffer<P, Vec<P::Subpixel>>, rect: [u32; 4], block: u32) {
    let [x0, y0, w, h] = rect;
    let (x1, y1) = (
        x0.saturating_add(w).min(buf.width()),
        y0.saturating_add(h).min(buf.height()),
    );
    let b = block.max(1);
    let channels = usize::from(P::CHANNEL_COUNT);
    let integer = P::Subpixel::DEFAULT_MAX_VALUE.to_f64().unwrap_or(1.0) > 1.0;
    let mut sum = vec![0f64; channels];
    let mut by = y0;
    while by < y1 {
        let bh = b.min(y1 - by);
        let mut bx = x0;
        while bx < x1 {
            let bw = b.min(x1 - bx);
            sum.iter_mut().for_each(|s| *s = 0.0);
            for y in by..by + bh {
                for x in bx..bx + bw {
                    for (s, c) in sum.iter_mut().zip(buf.get_pixel(x, y).channels()) {
                        *s += c.to_f64().unwrap_or(0.0);
                    }
                }
            }
            let n = f64::from(bw * bh);
            let mean: Vec<P::Subpixel> = sum
                .iter()
                .map(|s| {
                    let v = if integer { (s / n).round() } else { s / n };
                    num_traits::NumCast::from(v).unwrap_or(P::Subpixel::DEFAULT_MIN_VALUE)
                })
                .collect();
            let cell = *P::from_slice(&mean);
            for y in by..by + bh {
                for x in bx..bx + bw {
                    buf.put_pixel(x, y, cell);
                }
            }
            bx += bw;
        }
        by += bh;
    }
}

// ---------------------------------------------------------------------------------------------
// The write side.

/// Closing was asked for while a save runs.
const CLOSES_AFTER_SAVE: &str = "the window closes when the save is done";

fn apply_state(doc: &mut Doc, sel: &mut Selection, block: &mut u32, hooks: &Hooks) -> Result<()> {
    let state = &hooks.state;
    if let Some(b) = state.block {
        *block = b.max(1);
    }
    if let Some(r) = state.rect {
        sel.set(r);
    }
    for op in &state.ops {
        let quarters = match op {
            Op::TurnRight => Some(1),
            Op::TurnLeft => Some(3),
            Op::Crop | Op::Pixelize => None,
        };
        if let Some(quarters) = quarters {
            doc.turn(quarters)?;
            sel.clear();
            continue;
        }
        let (w, h) = doc.size();
        let rect = sel
            .pixels(Vec2::new(w as f32, h as f32))
            .context("SOPEN_STATE op needs a rect inside the image")?;
        match op {
            Op::Crop => {
                doc.crop(rect)?;
                sel.clear();
            }
            Op::Pixelize => {
                doc.pixelize(rect, *block)?;
            }
            Op::TurnRight | Op::TurnLeft => {}
        }
    }
    Ok(())
}

/// How [`open`] starts on a file it has whole.
enum Start {
    /// Decoded: the image window's parts.
    Decoded(Box<(ImageFile, Doc, Vec<String>)>),
    /// The decode is over the budget: the window that asks first (06 §7.3).
    Asking(Box<Streaming>),
}

/// The decoded image, or — its decode over `budget` — the window that shows the memory line
/// before any pixel buffer is asked for (06 §7.3: local images too). A run without a window
/// (`SOPEN_AUTOSAVE`) has nobody to ask and was told to save: it decodes.
fn decoded_or_asking(
    file: ImageFile,
    hooks: &Hooks,
    notices: Vec<String>,
    budget: u64,
) -> Result<Start> {
    match decode_unless_asking(file.original(), budget, !hooks.autosave)? {
        Some(doc) => Ok(Start::Decoded(Box::new((file, doc, notices)))),
        None => Ok(Start::Asking(Box::new(asking(
            file, hooks, notices, budget,
        )?))),
    }
}

/// The window that shows the memory line before any pixel buffer is asked for (06 §7.3), on a
/// file whose bytes are here.
fn asking(file: ImageFile, hooks: &Hooks, notices: Vec<String>, budget: u64) -> Result<Streaming> {
    let ImageFile {
        origin,
        original,
        cache_root,
        ..
    } = file;
    let bytes = Arc::try_unwrap(original).unwrap_or_else(|shared| (*shared).clone());
    let input = Input::Bytes(bytes);
    // A local file's memory line offers Hex view too: the file, read in place.
    let switch = origin
        .is_local()
        .then(|| HexSwitch::local(PathBuf::from(&origin.abs)));
    Ok(Streaming::new(input, origin, &cache_root, hooks, notices, budget)?.switching(switch))
}

/// The decode of `bytes`, or `None` when it must be asked about first (06 §7.3: what it needs
/// is over `budget`, and `ask` — there is a window to ask in): the decoder says so from the
/// header, before any memory is reserved for the pixels. One rule for every local image, in a
/// window of its own and in the file browser.
pub fn decode_unless_asking(bytes: &[u8], budget: u64, ask: bool) -> Result<Option<Doc>> {
    let asks = |need: u64, size: (u32, u32)| -> Result<()> {
        match probe::ask_decode(need, size, budget) {
            Some(_) if ask => Err(anyhow!(Asks)),
            _ => Ok(()),
        }
    };
    match Doc::decode_asking(bytes, &|| Ok(()), &asks) {
        Ok(doc) => Ok(Some(doc)),
        Err(e) if e.is::<Asks>() => Ok(None),
        Err(e) => Err(e),
    }
}

/// `SOPEN_KEYS` (a receipt hook): keys the window of its own plays as the owner's, one each time
/// it has settled — as the file browser plays them.
fn keys_hook() -> Result<std::collections::VecDeque<super::browser::Play>> {
    match std::env::var("SOPEN_KEYS") {
        Ok(text) => Ok(super::browser::parse_keys(&text)
            .map_err(|e| anyhow!("SOPEN_KEYS: {e}"))?
            .into()),
        Err(_) => Ok(Default::default()),
    }
}

/// Opens the image: the window, or the windowless `SOPEN_AUTOSAVE` run.
/// `notices` (where earlier copies' unsaved edits went) are shown whole in the window's rows.
/// `folder`: how a local image's window opens the browser on its folder on its last Esc
/// (M40-esc).
pub fn open(
    file: ImageFile,
    hooks: &Hooks,
    notices: Vec<String>,
    folder: Option<walk::Folder>,
) -> Result<Outcome> {
    // ← / → walk a local image's folder in this window (08 §4a).
    let walk = (file.origin.is_local()).then(|| {
        let walk = walk::Walk::local(file.cache_root.clone(), hooks.clone());
        (file.origin.abs.clone(), walk.with_folder(folder))
    });
    let (file, mut doc, notices) = match decoded_or_asking(file, hooks, notices, probe::BUDGET)? {
        Start::Decoded(parts) => *parts,
        Start::Asking(window) => return run_streaming(*window, hooks, walk.map(|(_, w)| w)),
    };
    let mut sel = Selection::default();
    let mut block = DEFAULT_BLOCK;
    apply_state(&mut doc, &mut sel, &mut block, hooks)?;
    if hooks.autosave {
        return autosave(file, &doc, hooks);
    }
    let title = file.origin.display();
    let (w, h) = doc.size();
    // Before the owner acts, on the terminal too: what Save will not keep and what Save cannot
    // do here (`notices` are already there: the caller printed them).
    if let Some(line) = doc.not_kept_line() {
        eprintln!("sopen: {line}");
    }
    if !file.can_replace() {
        eprintln!("sopen: {CANNOT_REPLACE}");
    }
    let mut window = ImageWindow::new(file, doc, sel, block, notices);
    window.ask_close = hooks.state.ask_close;
    window.restore_first = hooks.state.restore;
    window.scripted = hooks.screenshot.is_some();
    window.script = keys_hook()?;
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    // A window that shows the image near 1:1 where the screen allows (the two toolbar rows,
    // the frame, the status bar and the F-key row around it); eframe clamps to it.
    let size = [
        (w as f32 + 2.0 * super::chrome::CELL.x).clamp(640.0, 1400.0),
        (h as f32 + 121.0).clamp(420.0, 940.0),
    ];
    if let Some((abs, walk)) = walk {
        let first = Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait));
        let (walking, settles) = walk::Walking::new(Box::new(window), abs, walk, first);
        let run = super::run_window(&title, size, walking, hooks);
        // Never exit with a write in flight without its outcome on the terminal, nor before
        // Discard's end of a journal is on disk — of any image the window showed.
        let outcome = walk::settle_all(&settles, true);
        run?;
        return Ok(outcome);
    }
    let run = super::run_window(&title, size, window, hooks);
    // Never exit with a write in flight without its outcome on the terminal, nor before
    // Discard's end of the journal is on disk.
    let outcome = settle(&leftover, &journal_end, &outcome, true).unwrap_or_default();
    run?;
    Ok(outcome)
}

#[allow(clippy::print_stdout)] // A scripted run without a window: never under the TUI.
fn autosave(mut file: ImageFile, doc: &Doc, hooks: &Hooks) -> Result<Outcome> {
    if let Some(delay) = hooks.save_delay {
        eprintln!("waiting {} ms before saving", delay.as_millis());
        std::thread::sleep(delay);
    }
    let mut outcome = Outcome::default();
    if let Some(line) = doc.not_kept_line() {
        eprintln!("sopen: {line}");
    }
    // The Save records its steps in a journal of the state's edits (07 §3.1), as the window's
    // does. A scripted run keeps nothing of them — unless the outcome is unknown: then the next
    // open reconciles it.
    let take = doc
        .journal_edits()
        .filter(|ops| !ops.is_empty())
        .map(|ops| file::Take {
            rev: doc.rev(),
            basis: file.basis(),
            ops: ops.to_vec(),
        });
    let mut journal = match &take {
        Some(take) => match file::begin_journal(&file, take) {
            Ok(journal) => Some(journal),
            Err(e) => {
                eprintln!("sopen: the edits are not kept on disk: {e:#}");
                None
            }
        },
        None => None,
    };
    let saving = file::Saving::default();
    let saved = file.save_kept(doc.encoder(), &mut journal, take.as_ref(), &saving);
    if let Some(journal) = journal {
        if journal.pending_save().is_none() {
            if let Err(e) = journal.remove() {
                eprintln!("sopen: {e:#}");
            }
        }
    }
    match saved? {
        Saved::Written {
            remote,
            notes,
            not_kept,
            ..
        } => {
            outcome.saved = true;
            let (w, h) = doc.size();
            let line = format!("saved {remote} ({w}×{h} {})", format_name(doc.format));
            println!("{}", super::with_notes(&line, &not_kept));
            for note in notes {
                eprintln!("sopen: {note}");
            }
        }
        Saved::Refused { message, .. } => {
            outcome.conflict = true;
            outcome.refused = Some(message);
        }
        Saved::Found { notes } => {
            outcome.saved = true;
            for note in notes {
                eprintln!("sopen: {note}");
            }
        }
        Saved::Cancelled => bail!("{STOPPED}"),
        // No one to answer here (a run's own journal has no earlier Save): said, not written.
        Saved::Ask(left) => bail!("{}; nothing was written", left.line),
    }
    Ok(outcome)
}

// ---------------------------------------------------------------------------------------------
// The window.

/// Which context's textures `ctx` paints from (10 §7.2): a texture a window keeps is one
/// context's, and the terminal's context and a window's take turns with one viewer across a
/// switch — in the other, its id names nothing (or another texture). The manager's address: a
/// kept handle holds its manager alive, so no other manager has that address meanwhile.
pub(crate) fn textures_of(ctx: &egui::Context) -> usize {
    Arc::as_ptr(&ctx.tex_manager()) as usize
}

/// A picture for the clipboard: egui keeps premultiplied alpha, so a pixel that is neither
/// opaque nor fully transparent is rounded on the way (8-bit premultiplied).
fn color_image(picture: &image::RgbaImage) -> egui::ColorImage {
    let (w, h) = picture.dimensions();
    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], picture.as_raw())
}

/// A pasted picture (egui-winit hands it over premultiplied) as straight 8-bit RGBA.
fn rgba_image(pasted: &egui::ColorImage) -> image::RgbaImage {
    let [w, h] = pasted.size;
    let bytes = pasted
        .pixels
        .iter()
        .flat_map(|c| c.to_srgba_unmultiplied())
        .collect();
    image::RgbaImage::from_raw(w as u32, h as u32, bytes).expect("w×h×4 bytes")
}

/// Prints a finished save to the terminal — on the standard error, which `sopen --tui` keeps
/// until it lets the terminal go (the standard output is its screen) — records it in `outcome`
/// and returns the window's one-line status and what must be shown whole (the disclosure rows):
/// write notes, what was not kept, a refusal and where the edit went. Also used for a save still
/// in flight when the window went away.
fn report(result: &Result<JobDone>, outcome: &mut Outcome) -> (Status, Vec<String>) {
    match result {
        Ok(JobDone::Saved(Saved::Written {
            remote,
            backup,
            notes,
            not_kept,
        })) => {
            outcome.saved = true;
            outcome.refused = None;
            eprintln!(
                "{}",
                super::with_notes(&format!("saved {remote}"), not_kept)
            );
            for note in notes {
                eprintln!("sopen: {note}");
            }
            let status = Status::info(format!(
                "saved {remote} · original backed up at {}",
                backup.display()
            ));
            (status, notes.iter().chain(not_kept).cloned().collect())
        }
        Ok(JobDone::Saved(Saved::Refused { message, .. })) => {
            outcome.conflict = true;
            outcome.refused = Some(message.clone());
            eprintln!("sopen: {message}");
            (
                Status::error("not saved: the file changed"),
                vec![message.clone()],
            )
        }
        Ok(JobDone::Saved(Saved::Cancelled)) => {
            eprintln!("sopen: {STOPPED}");
            (Status::info(STOPPED), Vec::new())
        }
        Ok(JobDone::Saved(Saved::Found { notes })) => {
            outcome.saved = true;
            outcome.refused = None;
            for note in notes {
                eprintln!("sopen: {note}");
            }
            let line = notes.first().cloned().unwrap_or_default();
            (Status::info(line), notes.clone())
        }
        // A question the window asks (a save gone with its window: said, nothing written).
        Ok(JobDone::Saved(Saved::Ask(left))) => {
            eprintln!("sopen: {}; nothing was written", left.line);
            (
                Status::error("not saved: answer about the interrupted save's temporary file"),
                vec![left.line.clone()],
            )
        }
        // The encode before Save As: the modal reports what it saves.
        Ok(JobDone::Encoded(_)) => (Status::info("Save As…"), Vec::new()),
        Ok(JobDone::Copy(path, not_kept)) => {
            let line = super::with_notes(&format!("saved a copy at {path}"), not_kept);
            eprintln!("{line}");
            (
                Status::info(format!("saved a copy at {path}")),
                not_kept.clone(),
            )
        }
        Err(e) => {
            eprintln!("sopen: {e:#}");
            (Status::error("save failed"), vec![format!("{e:#}")])
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Save {
        close_after: bool,
    },
    SaveCopy {
        close_after: bool,
    },
    /// The encode Save As writes (07 §7, §8): the modal opens with its exact size.
    SaveAs {
        close_after: bool,
    },
}

struct Job {
    kind: JobKind,
    rev: u64,
    rx: Receiver<Result<JobDone>>,
}

enum JobDone {
    Saved(Saved),
    /// The copy's printed path and what it does not carry.
    Copy(String, Vec<String>),
    /// What Save As writes.
    Encoded(Encoded),
}

/// While a Save, a Save copy or Save As runs (07 §10, §3.1): no edit, undo or redo.
const SAVING: &str = "saving — editing resumes when the save is done";

/// A Save stopped by Esc before its rename (07 §10).
const STOPPED: &str = "stopped: nothing was written; the original is untouched";

/// Why the journal holds nothing for a picture Undo took past the last Save (07 §3's `NOT kept
/// on disk (<why>)`): its edits are not operations on the file as saved.
/// A Save waiting on the answer about an earlier Save's temp.
const ASKED: &str = "the save waits for your answer about the file at the interrupted save's \
     temporary path";

const PAST_THE_SAVE: &str = "undone past the last save, which the journal cannot replay";

/// The Save As modal over the window, with the revision its encoder took and what that encoder
/// did not keep.
struct SavingAs {
    modal: save_as::SaveAs,
    rev: u64,
    close_after: bool,
    not_kept: Vec<String>,
}

/// A recovery row's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Restore,
    Later,
    Discard,
    /// About a temp of uncertain ownership (07 §3.1).
    Remove,
    Keep,
}

/// `2026-11-20 11:42 UTC`.
fn when(t: SystemTime) -> String {
    let r = crate::cache::rfc3339(t);
    format!("{} {} UTC", &r[..10], &r[11..16])
}

/// A recovery row's words (07 §3): `unsaved edits from 2026-11-20 11:42 UTC (3 operations)
/// kept at ~/…`, then what stands in Restore's way, if anything.
fn row_line(row: &file::Found) -> String {
    let at = binary::tilde(row.orphan.dir());
    let gen = match &row.orphan.found {
        journal::Found::Edits(gen) => Some(gen),
        journal::Found::Unusable { generation, .. } => generation.as_ref(),
    };
    // What recovery worked around, then what the row's cut-off Save came to.
    let said: Vec<&str> = row
        .orphan
        .notes
        .iter()
        .chain(&row.said)
        .map(String::as_str)
        .collect();
    if row.landed {
        // Its edits are in the file: only the temp's question keeps the journal — and the
        // edits made after that Save, if any, which are offered once it is answered.
        let kept = if row.orphan.later_edits() {
            format!(
                "the edits made after it are kept at {at}, offered once the file at that save's \
                 temporary path is answered for"
            )
        } else {
            format!(
                "its journal is kept at {at} until the file at that save's temporary path is \
                 answered for"
            )
        };
        return format!("{} — {kept}", said.join("; "));
    }
    // No edit, whichever window wrote it: the record of a cut-off Save, and any question about
    // its file, is what is kept — nothing to restore.
    if row.orphan.holds_no_edit() {
        let line = format!("an interrupted save's record is kept at {at}");
        return said
            .iter()
            .fold(line, |line, note| format!("{line}; {note}"));
    }
    let mut line = match gen {
        Some(gen) if gen.head.kind != journal::Kind::Image => format!(
            "{} edits from {} kept at {at}",
            gen.head.kind.word(),
            when(gen.head.created)
        ),
        Some(gen) => format!(
            "unsaved edits from {} ({}) kept at {at}",
            when(gen.head.created),
            plural(gen.edits.lines().count(), "operation")
        ),
        None => format!("unsaved edits kept at {at}"),
    };
    match &row.restore {
        journal::Restore::Apply { notes } => {
            for note in notes {
                line.push_str(&format!(" — {note}"));
            }
        }
        journal::Restore::Ask => line.push_str(&format!(" — {}", journal::ASK_PENDING)),
        journal::Restore::Refuse { why } | journal::Restore::Unchecked { why } => {
            line.push_str(&format!(" — not restored: {why}"));
        }
        journal::Restore::OtherKind(kind) => line.push_str(&format!(
            " — made in the {} window; never applied here",
            kind.word()
        )),
    }
    for note in said {
        line.push_str(&format!("; {note}"));
    }
    line
}

struct ImageWindow {
    /// `host:/abs` (the file is locked by a running save; the title is not).
    title: String,
    /// False on a server without `posix-rename@openssh.com`: Save is off, Save copy works.
    can_replace: bool,
    doc: Doc,
    file: Arc<Mutex<ImageFile>>,
    tex: Option<TextureHandle>,
    /// Whose textures `tex` is among ([`textures_of`]).
    tex_in: usize,
    tex_rev: Option<u64>,
    sel: Selection,
    block: u32,
    /// The picture's view (08 §4a): contain or fill, zoom, pan — image pixels are its units.
    view: View,
    /// Full screen (`F`, 08 §4a): the picture over the whole screen, its status row kept.
    full: bool,
    /// The span (`Shift+F`, 17 §4): full screen over every display — never without `full`.
    span: bool,
    /// ← or → asked for the folder's previous or next image ([`super::Window::take_step`]).
    step: Option<i8>,
    /// The room the picture was last drawn in (points): what a key's zoom is about.
    room: Option<Vec2>,
    status: Status,
    job: Option<Job>,
    /// How many saves have ended — a result taken, a refusal, a stop: what a wait for a save's
    /// end counts (a queued Save has no `job` yet, so an empty `job` is not an end).
    saves_ended: u64,
    /// Saves that wrote the file (a Save, or a cut-off one found landed): [`super::Window::saves_landed`].
    saves_landed: u64,
    outcome: Arc<Mutex<Outcome>>,
    prompt: bool,
    close_ok: bool,
    /// Close was asked for while a save ran: close when it is done.
    close_when_done: bool,
    /// Where a save still in flight goes if the window is dropped anyway; `open` waits for it.
    leftover: Arc<Mutex<Option<Job>>>,
    /// The end of the journal Discard left waiting on a generation being written when the
    /// window went ([`file::Keeper::remove_when_written`]); `open` waits for it too.
    journal_end: super::JournalEnd,
    painted: bool,
    /// Device pixels per image pixel, for the status bar.
    zoom: f32,
    /// Where the last pass drew the image (screen ↔ image pixels).
    map: Option<Map>,
    /// Lines from open that must be read whole and stay (see [`super::disclosures`]).
    opened: Vec<String>,
    /// What the last write reported that must be read whole, and the next such report, held
    /// while the button is down.
    notices: Vec<String>,
    pending_notices: Option<Vec<String>>,
    /// How Cmd/Ctrl+V lays a picture into the rectangle.
    fit: clip::Fit,
    /// What Cut leaves and Fit puts around a pasted picture (opaque; see `transparent`).
    background: Color32,
    /// The background is transparent instead — offered only when the image has alpha.
    transparent: bool,
    /// The image's pixel type has alpha (never changes: the edits keep the pixel type).
    has_alpha: bool,
    /// Pasted text's colour.
    text_colour: Color32,
    /// A cut or paste whose key is still down (see [`Held`]).
    held: Option<Held>,
    /// `SOPEN_STATE` `close=ask`: closing is asked for on the first pass.
    ask_close: bool,
    /// `SOPEN_STATE` `restore=1`: Restore on the first recovery row is pressed once it is drawn.
    restore_first: bool,
    /// A preview in the file browser (02 §4.2): the picture fitted in a single-lined frame, no
    /// toolbars, status row or disclosures, and no input of its own.
    preview: bool,
    /// The picture a preview shows when the image is larger ([`fitted`], made off this thread);
    /// the hand-over shows the image itself again.
    shown: Option<image::RgbaImage>,
    /// The picture a terminal draws ([`ImageWindow::terminal_picture`]), and what it was made
    /// of: the picture's revision, and whether it is the preview's `shown`.
    in_terminal: Option<(u64, bool, super::cells::Picture)>,
    /// This window's place among every image window of the process ([`GENERATION`]): in its
    /// picture's key, as its revisions start at 0 in each window.
    generation: u64,
    /// A file at a revision ([`super::Window::set_read_only`]): the picture's own read-only
    /// reason (an animated image's), set aside while [`AT_A_REVISION`] stands for it. Nothing
    /// is edited or saved then, no journal is written and none of an earlier session's is
    /// looked for (that look may reconcile a cut-off Save on the file).
    at_revision: Option<Option<String>>,
    /// The journal of this session's edits (07 §3).
    keeper: file::Keeper,
    /// The revision last handed to the journal's schedule.
    kept_rev: u64,
    /// The journals earlier sessions left, each a row until it is answered (07 §3 Recovery).
    rows: Vec<file::Found>,
    /// A save asked for, waiting for the journal to hold the edits it writes (and for the look
    /// for earlier sessions' journals): [`ImageWindow::launch`] starts it then.
    queued: Option<JobKind>,
    /// A generation at once was asked for while that look was out.
    flush_wanted: bool,
    /// The journal's keeper wakes the window when a generation is in (set on the first pass).
    waking: bool,
    /// Tests: where Save As's fill waits.
    save_as_hold: Option<Arc<file::Hold>>,
    /// The question a queued Save waits on (07 §3.1, [`file::Saved::Ask`]): a file at the temp
    /// path of this session's cut-off Save, sopen unsure it is its own.
    asking: Option<file::LeftTemp>,
    /// Its Remove it, running on a worker.
    answering: Option<Receiver<std::result::Result<String, String>>>,
    /// Its Keep it, for the Save that goes on.
    kept_temp: Option<String>,
    /// A Remove it running on a worker, for the row of this journal.
    removing: Option<(PathBuf, Receiver<std::result::Result<String, String>>)>,
    /// They were looked for: on the first pass as the image window, never as a preview (a
    /// listing holds each journal's lock until it is answered).
    listed: bool,
    /// The look for them, on a worker (it may reconcile a cut-off Save over the connection):
    /// no Save until it is back.
    recovering: Option<Receiver<file::Recovered>>,
    /// The Save As modal while it is open (07 §7).
    saving_as: Option<SavingAs>,
    /// The folder Save As's field starts in (`binary::download_dir()`).
    save_as_folder: PathBuf,
    /// The file's name (Save As's field).
    name: String,
    /// What the journal's edits are against: the file as read, then as last saved.
    basis: file::Basis,
    /// The running Save's progress and Cancel (07 §10), and where on the line of edits it took
    /// the picture.
    saving: Arc<file::Saving>,
    save_spot: Spot,
    /// Where the running Save's encoder leaves its bytes: the file's, once it landed.
    save_landing: Landing,
    /// A Save whose outcome is unknown: its revision and place, for when the next Save finds
    /// it landed (07 §3.1).
    pending: Option<(u64, Spot)>,
    /// That Save's encoder's bytes: the file's, once it is found landed ([`Doc::landed`]).
    pending_landing: Option<Landing>,
    /// A scripted run (`SOPEN_SCREENSHOT`): its edits are the state's, and it keeps no journal
    /// of them — unless a Save's outcome is unknown.
    scripted: bool,
    /// `SOPEN_KEYS`: keys played as the owner's own, one each time the window has settled.
    script: std::collections::VecDeque<super::browser::Play>,
    script_gap: u8,
}

/// A Cut or Paste whose key has not been let go yet. egui-winit 0.37 drops winit's key-repeat
/// flag (`repeat: _` in its `on_keyboard_input`), so a Cmd/Ctrl+X or V held a moment too long
/// arrives as the same event again: a second Cut would put the blank the first one left on the
/// clipboard, a second Paste would draw over the first. While one is held, more of its events
/// are that repeat and are ignored; it ends when its key comes up (winit forwards that key-up
/// even with Cmd held on macOS, `platform_impl/macos/app.rs`), when Cmd/Ctrl comes up, or when
/// the window loses focus (where a key-up can go missing). The next press is a new cut or
/// paste, whatever it pastes and wherever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Cut,
    Paste,
}

impl Held {
    /// The keys that make it: Cmd/Ctrl+X or V, or a keyboard's own Cut or Paste key.
    fn keys(self) -> [Key; 2] {
        match self {
            Held::Cut => [Key::X, Key::Cut],
            Held::Paste => [Key::V, Key::Paste],
        }
    }
}

impl Drop for ImageWindow {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            *self.leftover.lock().unwrap() = Some(job);
        }
        // Discard came while a generation was being written: the journal goes once it is in —
        // waited for on a thread of its own, which the window's opener waits for. (Edits made
        // since are kept unless they were undone; a scripted run's go with it, below.)
        if self.keeper.removing() {
            let later = !self.scripted && self.doc.unsaved();
            if let Some(end) = self.keeper.remove_when_written(later) {
                self.journal_end.set(end);
            }
        }
        // A scripted run's edits are its state's, not the owner's: nothing of them is kept —
        // unless a Save's outcome is unknown (the next open reconciles it).
        if self.scripted
            && self.at_revision.is_none()
            && self.keeper.settle_writer().pending_save() == Some(false)
        {
            if let Err(e) = self.keeper.remove() {
                eprintln!("sopen: {e:#}");
            }
        }
    }
}

impl ImageWindow {
    /// The window as `open` makes it. `notices` (where earlier copies' unsaved edits went)
    /// and what Save cannot do here are read whole, in the always-visible rows, for the whole
    /// session; the one-line status is for short news.
    fn new(
        file: ImageFile,
        mut doc: Doc,
        sel: Selection,
        block: u32,
        notices: Vec<String>,
    ) -> Self {
        let can_replace = file.can_replace();
        doc.share_source(&file.original);
        // Looked up only when text is pasted, but enumerating the fonts takes a moment.
        fonts::prefetch();
        let has_alpha = doc.img.color().has_alpha();
        let opened = notices
            .into_iter()
            .chain((!can_replace).then(|| CANNOT_REPLACE.to_string()))
            .collect();
        let keeper = file::Keeper::new(&file);
        let (name, basis) = (file.origin.parent().1, file.basis());
        Self {
            title: file.origin.display(),
            can_replace,
            doc,
            file: Arc::new(Mutex::new(file)),
            tex: None,
            tex_in: 0,
            tex_rev: None,
            sel,
            block,
            view: View::default(),
            full: false,
            span: false,
            step: None,
            room: None,
            status: Status::default(),
            job: None,
            saves_ended: 0,
            saves_landed: 0,
            outcome: Arc::default(),
            prompt: false,
            close_ok: false,
            close_when_done: false,
            leftover: Arc::default(),
            journal_end: super::JournalEnd::default(),
            painted: false,
            zoom: 1.0,
            map: None,
            opened,
            notices: Vec::new(),
            pending_notices: None,
            fit: clip::Fit::default(),
            background: Color32::WHITE,
            transparent: false,
            has_alpha,
            text_colour: Color32::BLACK,
            held: None,
            ask_close: false,
            restore_first: false,
            preview: false,
            shown: None,
            in_terminal: None,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            at_revision: None,
            keeper,
            kept_rev: 0,
            rows: Vec::new(),
            removing: None,
            asking: None,
            answering: None,
            kept_temp: None,
            queued: None,
            flush_wanted: false,
            waking: false,
            save_as_hold: None,
            listed: false,
            recovering: None,
            saving_as: None,
            save_as_folder: binary::download_dir(),
            name,
            basis,
            saving: file::Saving::new(),
            save_spot: Spot { at: 0, era: 0 },
            save_landing: Landing::default(),
            pending: None,
            pending_landing: None,
            scripted: false,
            script: Default::default(),
            script_gap: 0,
        }
    }

    /// A save runs or waits in its queue (tests: "started").
    #[cfg(test)]
    fn saving_or_queued(&self) -> bool {
        self.job.is_some() || self.queued.is_some()
    }

    /// The save asked for after [`ImageWindow::saves_ended`] was `since` has ended: its result
    /// taken (or it was refused or stopped), and nothing runs, waits in the queue or is open in
    /// Save As (tests).
    #[cfg(test)]
    fn save_ended(&self, since: u64) -> bool {
        self.saves_ended > since
            && self.job.is_none()
            && self.queued.is_none()
            && self.saving_as.is_none()
    }

    /// Nothing runs or waits: no save, no generation being written or due, the look for
    /// earlier sessions' journals back (tests).
    #[cfg(test)]
    fn quiet(&self) -> bool {
        self.job.is_none()
            && self.queued.is_none()
            && self.recovering.is_none()
            && self.removing.is_none()
            && self.keeper.settled()
    }

    /// A Save, a Save copy or Save As is under way: the picture takes no edit, undo or redo
    /// until it ends (07 §10, §3.1).
    fn edits_held(&self) -> bool {
        self.job.is_some() || self.saving_as.is_some() || self.queued.is_some()
    }

    /// An edit asked for while they are held: nothing happens, and the status row says why.
    fn held_back(&mut self) -> bool {
        if self.edits_held() {
            self.status = Status::info(SAVING);
        }
        self.edits_held()
    }

    /// The generation the journal would write now: the picture's operations on the file.
    fn take(&self, ops: &[Edit]) -> file::Take {
        file::Take {
            rev: self.doc.rev(),
            basis: self.basis.clone(),
            ops: ops.to_vec(),
        }
    }

    /// The journal, each pass (07 §3): nothing while a save runs; gone once nothing is unsaved;
    /// a generation at most [`journal::DELAY`] after a change, written on a worker; `NOT kept`
    /// for a picture no operations on the file make.
    fn keep(&mut self, ctx: &egui::Context) {
        // Nothing for a file at a revision: no generation is written once it is one — not
        // even the one asked for while another was being written, which polling the keeper
        // would start.
        if self.at_revision.is_some() {
            return;
        }
        self.keeper.poll();
        // Nothing while a Save runs, nor while the look for earlier sessions' journals is out:
        // it would take a journal this session is making for an earlier one's.
        if self.job.is_some() || self.saving_as.is_some() || self.recovering.is_some() {
            return;
        }
        // A generation asked for at once while that look was out (focus loss, closing, a Save).
        if std::mem::take(&mut self.flush_wanted) {
            self.keep_now();
        }
        if self.queued.is_some() {
            return;
        }
        let rev = self.doc.rev();
        let ops = match self.doc.journal_edits() {
            _ if !self.doc.unsaved() => None,
            Some([]) => None,
            Some(ops) => Some(Ok(ops.to_vec())),
            None => Some(Err(())),
        };
        let Some(ops) = ops else {
            // Nothing to keep: the edits are in the file or a copy, or there are none — but a
            // Save whose outcome is unknown keeps its record for a reconciliation (07 §3.1).
            if self.keeper.holds() && self.keeper.pending_save() == Some(false) {
                if let Err(e) = self.keeper.remove() {
                    self.status = Status::error(format!("{e:#}"));
                }
            }
            self.kept_rev = rev;
            return;
        };
        // The window is going (Discard, or a Save that closes it landed): nothing more is
        // written — a pass before it goes must not write the discarded edits back.
        if self.close_ok {
            return;
        }
        let now = std::time::Instant::now();
        if rev != self.kept_rev {
            self.keeper.changed(rev, now);
            self.kept_rev = rev;
        }
        match ops {
            Err(()) => self.keeper.cannot(PAST_THE_SAVE),
            Ok(ops) if self.keeper.is_due(now) => {
                let take = self.take(&ops);
                self.keeper.write_later(take);
            }
            Ok(_) => {
                if let Some(due) = self.keeper.due() {
                    ctx.request_repaint_after(due.saturating_duration_since(now));
                }
            }
        }
    }

    /// A generation at once (07 §3: focus loss, closing, before a Save starts) — when there is
    /// something to keep. Written on a worker, never waited for on the window's thread: a Save
    /// waits in its queue until it is in ([`ImageWindow::launch`]). While the look for earlier
    /// sessions' journals is out, it is asked for once that is back.
    fn keep_now(&mut self) {
        if self.at_revision.is_some() {
            return;
        }
        self.keeper.poll();
        // The window is going: a focus loss on its way out keeps nothing ([`ImageWindow::keep`]).
        if self.close_ok {
            return;
        }
        if self.recovering.is_some() {
            self.flush_wanted = true;
            return;
        }
        // While a save runs nothing changes (the journal was written as it started), and its
        // worker has the journal.
        if self.job.is_some() || self.saving_as.is_some() {
            return;
        }
        // Nothing to keep now (back to the file, or past a Save): a generation still due for an
        // earlier picture is not written — a queued Save waits on nothing.
        let ops = match self.doc.journal_edits() {
            _ if !self.doc.unsaved() => return self.keeper.unschedule(),
            Some([]) => return self.keeper.unschedule(),
            None => return self.keeper.cannot(PAST_THE_SAVE),
            Some(ops) => ops,
        };
        let rev = self.doc.rev();
        if rev != self.kept_rev {
            self.keeper.changed(rev, std::time::Instant::now());
            self.kept_rev = rev;
        }
        let take = self.take(ops);
        self.keeper.flush(take);
    }

    /// The journals earlier sessions left (07 §3 Recovery), looked for once, as the image
    /// window (never as a preview), and never for a file at a revision: the look may reconcile
    /// a cut-off Save on the file — a write — and nothing of another session is restored there.
    fn list_journals(&mut self, ctx: &egui::Context) {
        if self.at_revision.is_some() || std::mem::replace(&mut self.listed, true) {
            return;
        }
        // The whole hash the journal keeps as evidence, taken off this thread before an edit
        // asks for it (a stream gave it already).
        let basis = self.basis.clone();
        let _ = std::thread::Builder::new()
            .name("image-hash".into())
            .spawn(move || {
                basis.whole();
            });
        let (tx, rx) = mpsc::channel();
        let (file, basis, ctx) = (self.file.clone(), self.basis.clone(), ctx.clone());
        let fs = self.keeper.fs();
        let spawned = std::thread::Builder::new()
            .name("image-recover".into())
            .spawn(move || {
                let _ = tx.send(file::recover(&file, &basis, &fs));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.recovering = Some(rx),
            Err(e) => self.opened.push(format!(
                "earlier unsaved edits could not be looked for: {e}"
            )),
        }
    }

    /// The look for earlier sessions' journals, once it is back: its rows, and what it settled.
    fn poll_recovery(&mut self) {
        let Some(rx) = &self.recovering else {
            return;
        };
        let found = match rx.try_recv() {
            Ok(found) => found,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => file::Recovered::default(),
        };
        self.recovered(found);
    }

    fn recovered(&mut self, found: file::Recovered) {
        self.recovering = None;
        for note in &found.notes {
            eprintln!("sopen: {note}");
        }
        self.opened.extend(found.notes);
        self.rows = found.rows;
    }

    /// Restore (07 §3): the row's operations replayed on the picture as decoded — only while it
    /// has no edits of its own — and its journal this session's from now on.
    fn restore(&mut self, at: usize) {
        // The edits are replayed on the file: the picture must be it, with no edits of its own
        // — or only edits that leave it the file's (R then L), which the journal keeps first.
        let on_the_file =
            (self.doc.journal_edits()).is_some_and(|ops| ops.is_empty() || !self.doc.dirty());
        if self.edits_held() || !on_the_file {
            return self.status = Status::error(
                "Restore replays its edits on the file as it is: undo your edits first",
            );
        }
        if self.rows[at].temp.is_some() || self.rows[at].landed {
            return self.status =
                Status::error("answer about the interrupted save's temporary file first");
        }
        if !self.keeper.settled() {
            return self.status =
                Status::info("the journal is being written — Restore again in a moment");
        }
        // Checked again here: a Save since the listing made another file of it.
        file::recheck(&self.basis, &mut self.rows[at]);
        if !matches!(
            self.rows[at].restore,
            journal::Restore::Apply { .. } | journal::Restore::Ask
        ) {
            return self.status =
                Status::error(format!("not restored: {}", row_line(&self.rows[at])));
        }
        let row = self.rows.remove(at);
        let journal::Found::Edits(gen) = &row.orphan.found else {
            return self.rows.insert(at, row);
        };
        let edits = gen.edits.clone();
        let orphan = &row.orphan;
        let mut paste = |sha: &journal::Sha| orphan.read_paste(sha);
        let turned = self.doc.turned();
        match self.doc.replay(&edits, &mut paste, fonts::hangul()) {
            Ok(n) => {
                self.status = Status::info(format!("restored {}", plural(n, "edit")));
                self.reframed(turned);
                match row.orphan.adopt() {
                    Ok(mut journal) => {
                        // A Save its session left cut off ends here: its row named what to
                        // check, and these edits are now this window's.
                        if journal.pending_save().is_some() {
                            if let Err(e) = journal.clear_save() {
                                self.opened.push(format!("{e:#}"));
                            }
                        }
                        self.keeper.adopt(journal);
                    }
                    Err(e) => self
                        .opened
                        .push(format!("the restored edits are kept anew: {e:#}")),
                }
            }
            Err(e) => {
                // Nothing was applied (the replay checks every edit first); the row stays.
                self.status = Status::error(format!("not restored: {e:#}"));
                self.rows.insert(at, row);
            }
        }
        self.tex_rev = None;
    }

    /// The rows of the journals earlier sessions left: what each holds, where it is kept, and
    /// Restore (where its check passed), Later and Discard — buttons, not plain-letter keys. A
    /// temp of uncertain ownership is asked about first — Remove it, Keep it — and Restore and
    /// Discard wait for the answer; Later asks it again on the next open. A journal whose Save
    /// landed offers only that question. A row whose removal is running takes no answer.
    fn recovery_rows(&mut self, ui: &mut egui::Ui) {
        let mut answer = None;
        // While a removal runs, no row takes an answer (one runs at a time).
        let busy = self.removing.is_some();
        // `restore=1`: the first row's Restore, pressed as a click would.
        let press_first = self.restore_first && !self.rows.is_empty() && !busy;
        for (i, row) in self.rows.iter().enumerate() {
            let line = row_line(row);
            let pending = busy;
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(line).color(ui.visuals().warn_fg_color));
                ui.add_enabled_ui(!pending, |ui| {
                    if let Some(left) = &row.temp {
                        ui.label(egui::RichText::new(&left.line).color(ui.visuals().warn_fg_color));
                        if ui.button("Remove it").clicked() {
                            answer = Some((i, Answer::Remove));
                        }
                        if ui.button("Keep it").clicked() {
                            answer = Some((i, Answer::Keep));
                        }
                    } else if !row.landed {
                        // A journal that holds no edit has nothing to restore.
                        let can = matches!(
                            row.restore,
                            journal::Restore::Apply { .. } | journal::Restore::Ask
                        ) && !row.orphan.holds_no_edit();
                        let label = if matches!(row.restore, journal::Restore::Ask) {
                            "Restore anyway"
                        } else {
                            "Restore"
                        };
                        if can && (ui.button(label).clicked() || (i == 0 && press_first)) {
                            answer = Some((i, Answer::Restore));
                        }
                    }
                    if ui
                        .button("Later")
                        .on_hover_text("asked again on the next open")
                        .clicked()
                    {
                        answer = Some((i, Answer::Later));
                    }
                    if row.temp.is_none()
                        && !row.landed
                        && ui
                            .button("Discard")
                            .on_hover_text(format!(
                                "deletes the kept edits at {}",
                                binary::tilde(row.orphan.dir())
                            ))
                            .clicked()
                    {
                        answer = Some((i, Answer::Discard));
                    }
                });
            });
        }
        if press_first {
            self.restore_first = false;
        }
        if let Some((i, answer)) = answer {
            self.answer(i, answer);
        }
    }

    /// A recovery row's answer. Remove it runs on a worker ([`ImageWindow::poll_removal`]); while
    /// it runs, that row takes no answer.
    fn answer(&mut self, i: usize, answer: Answer) {
        if self.removing.is_some() {
            return;
        }
        // Restore, Discard, Remove it and Keep it all write: not for a file at a revision.
        if self.at_revision.is_some() && answer != Answer::Later {
            return self.status = Status::error(format!("cannot answer: {AT_A_REVISION}"));
        }
        match answer {
            Answer::Restore => self.restore(i),
            Answer::Later => drop(self.rows.remove(i)),
            Answer::Discard => {
                if let Err(e) = self.rows.remove(i).orphan.remove() {
                    self.status = Status::error(format!("{e:#}"));
                }
            }
            Answer::Keep => {
                self.rows[i].temp = None;
                self.temp_answered(i);
            }
            Answer::Remove => {
                let Some(left) = self.rows[i].temp.clone() else {
                    return;
                };
                if self.edits_held() || self.recovering.is_some() {
                    return self.status =
                        Status::info("the file is busy — answer again in a moment");
                }
                let dir = self.rows[i].orphan.dir().to_path_buf();
                let (tx, rx) = mpsc::channel();
                let file = self.file.clone();
                let spawned = std::thread::Builder::new()
                    .name("image-remove-temp".into())
                    .spawn(move || {
                        let _ = tx.send(file::remove_left(&file, &left));
                    });
                match spawned {
                    Ok(_) => {
                        self.removing = Some((dir, rx));
                        self.status = Status::info("checking the file before removing it…");
                    }
                    Err(e) => self.status = Status::error(format!("{e}")),
                }
            }
        }
    }

    /// A temp's question answered (Keep it, or a removal done): its `save` record ends, and a
    /// journal whose Save landed is retired — its edits are in the file — unless it holds edits
    /// made after that Save: then the row becomes theirs, offered as an open with nothing to ask
    /// offers them. A journal left holding no edit goes.
    fn temp_answered(&mut self, i: usize) {
        if self.rows[i].landed {
            let row = self.rows.remove(i);
            // The note `landed` adds repeats the row's words: they are said once.
            let notes = row.orphan.notes.clone();
            match row.orphan.landed() {
                Ok(None) => {}
                Ok(Some(mut later)) => {
                    later.notes = notes;
                    match file::after_the_answer(later, row.said, &self.basis) {
                        Ok(Some(found)) => self.rows.insert(i, found),
                        Ok(None) => {}
                        Err(e) => self.status = Status::error(format!("{e:#}")),
                    }
                }
                Err(e) => self.status = Status::error(format!("{e:#}")),
            }
            return;
        }
        if let Err(e) = self.rows[i].orphan.clear_save() {
            return self.status = Status::error(format!("{e:#}"));
        }
        if self.rows[i].orphan.holds_no_edit() {
            if let Err(e) = self.rows.remove(i).orphan.remove() {
                self.status = Status::error(format!("{e:#}"));
            }
        }
    }

    /// The question a queued Save waits on (07 §3.1): Remove it — only the file shown, checked
    /// again on a worker — or Keep it; the Save goes on after the answer. Its buttons are off
    /// while Remove it runs.
    fn asked_row(&mut self, ui: &mut egui::Ui) {
        let Some(left) = &self.asking else {
            return;
        };
        let free = self.answering.is_none();
        let mut answer = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&left.line).color(ui.visuals().warn_fg_color));
            if ui
                .add_enabled(free, egui::Button::new("Remove it"))
                .clicked()
            {
                answer = Some(Answer::Remove);
            }
            if ui.add_enabled(free, egui::Button::new("Keep it")).clicked() {
                answer = Some(Answer::Keep);
            }
        });
        match answer {
            Some(Answer::Keep) => {
                let left = self.asking.take().expect("asked");
                self.kept_temp = Some(left.path);
                self.status = Status::info(format!(
                    "the file at the interrupted save's temporary path is kept · {SAVING}"
                ));
            }
            Some(Answer::Remove) => {
                let left = left.clone();
                let (tx, rx) = mpsc::channel();
                let file = self.file.clone();
                let spawned = std::thread::Builder::new()
                    .name("image-remove-temp".into())
                    .spawn(move || {
                        let _ = tx.send(file::remove_left(&file, &left));
                    });
                match spawned {
                    Ok(_) => {
                        self.answering = Some(rx);
                        self.status = Status::info("checking the file before removing it…");
                    }
                    Err(e) => self.status = Status::error(format!("{e}")),
                }
            }
            _ => {}
        }
    }

    /// Remove it for the queued Save's question, once it is back: removed — the Save goes on;
    /// kept (it was not the file shown, or could not be checked) — the Save is refused, with
    /// why, and the next Save asks about the file there then.
    fn poll_answer(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.answering else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("the removal stopped without a result".to_string())
            }
        };
        self.answering = None;
        self.asking = None;
        match result {
            Ok(line) => self.status = Status::info(format!("{line} · {SAVING}")),
            Err(why) => {
                self.queued = None;
                self.saves_ended += 1;
                self.status = Status::error(format!("not saved: {why}"));
                self.pending_notices = Some(vec![format!(
                    "{why} — not saved; Save again to be asked about the file there now"
                )]);
                if std::mem::take(&mut self.close_when_done) && self.doc.unsaved() {
                    self.prompt = true;
                }
            }
        }
        if self.queued.is_some() {
            self.launch(ctx);
        }
    }

    /// A removal asked for by Remove it, once it is back: its row answered when it went; kept,
    /// with why, when the file was not the one asked about.
    fn poll_removal(&mut self) {
        let Some((dir, rx)) = &self.removing else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("the removal stopped without a result".to_string())
            }
        };
        let dir = dir.clone();
        self.removing = None;
        let Some(i) = self.rows.iter().position(|r| r.orphan.dir() == dir) else {
            return;
        };
        match result {
            Ok(line) => {
                self.status = Status::info(line);
                self.rows[i].temp = None;
                self.temp_answered(i);
            }
            Err(why) => {
                // The file and the record stay: the question is asked again, with why.
                self.rows[i].said.push(why.clone());
                self.status = Status::error(why);
            }
        }
    }

    /// The window as a preview ([`embed_preview`]).
    fn previewing(file: ImageFile, doc: Doc, shown: Option<image::RgbaImage>) -> Self {
        let mut window = Self::new(file, doc, Selection::default(), DEFAULT_BLOCK, Vec::new());
        window.preview = true;
        window.shown = shown;
        window
    }

    fn bounds(&self) -> Vec2 {
        let (w, h) = self.doc.size();
        Vec2::new(w as f32, h as f32)
    }

    fn rect(&self) -> Option<[u32; 4]> {
        self.sel.pixels(self.bounds())
    }

    fn report(&mut self, result: Result<String>) {
        self.status = match result {
            Ok(text) => Status::info(text),
            Err(e) => Status::error(format!("{e:#}")),
        };
    }

    fn crop(&mut self) {
        if self.held_back() {
            return;
        }
        let Some(rect) = self.rect() else {
            return self.status = Status::error("draw a rectangle first");
        };
        let done = self.doc.crop(rect);
        if done.is_ok() {
            self.sel.clear();
            self.view.refit();
        }
        self.report(done);
    }

    fn pixelize(&mut self) {
        if self.held_back() {
            return;
        }
        let Some(rect) = self.rect() else {
            return self.status = Status::error("draw a rectangle first");
        };
        let done = self.doc.pixelize(rect, self.block);
        self.report(done);
    }

    fn undo(&mut self) {
        if self.held_back() {
            return;
        }
        let turned = self.doc.turned();
        if self.doc.undo() {
            self.status = Status::info("undone");
            self.reframed(turned);
        }
    }

    /// `R` / `L` (VW-orient): the picture turned `quarters` quarters clockwise — an edit, so not
    /// while a Save holds them.
    fn turn(&mut self, quarters: u8) {
        if self.held_back() {
            return;
        }
        let turned = self.doc.turned();
        match self.doc.turn(quarters) {
            Ok(line) => {
                self.status = Status::info(line);
                self.reframed(turned);
            }
            Err(e) => self.status = Status::error(format!("{e:#}")),
        }
    }

    /// The picture's frame turned since it was `turned` (a turn, or Undo / Redo across one): a
    /// rectangle drawn in the old frame means other pixels now, so it goes, and the zoom and the
    /// pan start again — contain or fill as before, for the turned size.
    fn reframed(&mut self, turned: u8) {
        if self.doc.turned() != turned {
            self.sel.clear();
            self.view = View {
                fill: self.view.fill,
                ..View::default()
            };
        }
    }

    /// The background as the edits take it: transparent only where the image has alpha.
    fn background(&self) -> clip::Colour {
        let [r, g, b, _] = self.background.to_srgba_unmultiplied();
        let a = if self.transparent && self.has_alpha {
            0
        } else {
            255
        };
        [r, g, b, a]
    }

    /// Cmd/Ctrl+C: the rectangle, or the whole image, to the system clipboard (eframe hands the
    /// picture to egui-winit, which writes it with arboard).
    fn copy(&mut self, ctx: &egui::Context) {
        match self.doc.copy(self.rect()) {
            Ok(picture) => {
                let (w, h) = picture.dimensions();
                ctx.copy_image(color_image(&picture));
                self.status = Status::info(format!("copied {w}×{h}"));
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// Cmd/Ctrl+X: copy, then the rectangle in the background colour.
    fn cut(&mut self, ctx: &egui::Context) {
        match self.doc.cut(self.rect(), self.background()) {
            Ok((picture, line)) => {
                ctx.copy_image(color_image(&picture));
                self.report(Ok(line));
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// A paste's result. One made without a rectangle selects what it covers; one made into a
    /// rectangle keeps it.
    fn pasted(&mut self, done: Result<(String, [u32; 4])>) {
        let had_rect = self.rect().is_some();
        if let Ok((_, area)) = &done {
            if !had_rect && area[2] > 0 && area[3] > 0 {
                self.sel.set(*area);
            }
        }
        self.report(done.map(|(line, _)| line));
    }

    /// Cmd/Ctrl+C, X and V. egui-winit turns these shortcuts into these events — never into
    /// key presses — and for V reads the system clipboard: its text when it holds text, else
    /// its image. Not while a text field has the keyboard (its own copy and paste) or the close
    /// prompt is up. The events are taken in order with the key-ups, focus and modifier changes
    /// that end a held one ([`Held`]) — also while the shortcuts themselves are off, so that a
    /// key let go meanwhile is not missed.
    fn clipboard(&mut self, ctx: &egui::Context) {
        let off = self.prompt || self.saving_as.is_some() || ctx.text_edit_focused();
        let events: Vec<egui::Event> = ctx.input(|i| {
            i.events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        egui::Event::Copy
                            | egui::Event::Cut
                            | egui::Event::Paste(_)
                            | egui::Event::PasteImage(_)
                            | egui::Event::Key { pressed: false, .. }
                            | egui::Event::WindowFocused(false)
                            | egui::Event::ModifiersChanged(_)
                    )
                })
                .cloned()
                .collect()
        });
        for event in events {
            let action = match &event {
                egui::Event::Key { key, .. } => {
                    if self.held.is_some_and(|h| h.keys().contains(key)) {
                        self.held = None;
                    }
                    continue;
                }
                egui::Event::WindowFocused(_) => {
                    self.held = None;
                    continue;
                }
                egui::Event::ModifiersChanged(mods) => {
                    if !mods.command {
                        self.held = None;
                    }
                    continue;
                }
                egui::Event::Cut => Some(Held::Cut),
                egui::Event::Paste(_) | egui::Event::PasteImage(_) => Some(Held::Paste),
                _ => None,
            };
            if off || (action.is_some() && self.held == action) {
                continue;
            }
            if action.is_some() && self.held_back() {
                // A cut or paste while a save runs does nothing (07 §10); its repeats neither.
                self.held = action;
                continue;
            }
            match &event {
                egui::Event::Copy => self.copy(ctx),
                egui::Event::Cut => self.cut(ctx),
                egui::Event::Paste(text) => {
                    let [r, g, b, a] = self.text_colour.to_srgba_unmultiplied();
                    let done =
                        self.doc
                            .paste_text(self.rect(), text, [r, g, b, a], fonts::hangul());
                    self.pasted(done);
                }
                egui::Event::PasteImage(image) => {
                    let picture = rgba_image(image);
                    let done =
                        self.doc
                            .paste_image(self.rect(), &picture, self.fit, self.background());
                    self.pasted(done);
                }
                _ => {}
            }
            if action.is_some() {
                self.held = action;
            }
        }
    }

    fn redo(&mut self) {
        if self.held_back() {
            return;
        }
        let turned = self.doc.turned();
        if self.doc.redo() {
            self.status = Status::info("redone");
            self.reframed(turned);
        }
    }

    fn start(&mut self, ctx: &egui::Context, kind: JobKind) {
        if self.edits_held() {
            return;
        }
        if let Some(reason) = &self.doc.read_only {
            return self.status = Status::error(format!("cannot save: {reason}"));
        }
        if matches!(kind, JobKind::Save { .. }) {
            if !self.can_replace {
                return self.status = Status::error(CANNOT_REPLACE);
            }
            if !self.doc.dirty() {
                return self.status = Status::info("no changes to save");
            }
        }
        // Before any save starts, the journal holds the edits it writes (07 §3): a generation is
        // asked for now, and the save waits in its queue until it is in — and until the look
        // for earlier sessions' journals is back (it may be reconciling over the connection).
        // Nothing waits on the window's thread; no edit happens meanwhile.
        self.queued = Some(kind);
        self.status = Status::info(SAVING);
        self.keep_now();
        self.launch(ctx);
    }

    /// A save in its queue, dropped: the window shows a file at a revision now. Nothing of it
    /// was sent; its question, if it waits on one, stays in its record for the next open.
    fn refuse_queued(&mut self) {
        if self.queued.take().is_some() {
            self.saves_ended += 1;
            self.status = Status::error(format!("cannot save: {AT_A_REVISION}"));
        }
        if self.answering.is_none() {
            self.asking = None;
        }
    }

    /// The queued save, once the journal holds its edits and nothing else is in its way.
    fn launch(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.queued else {
            return;
        };
        // Where a queued save starts writing: never for a file at a revision, however late it
        // became one.
        if self.at_revision.is_some() {
            self.refuse_queued();
            // A close that waited for it goes ahead: nothing is left to ask about.
            if std::mem::take(&mut self.close_when_done) {
                super::request_close(ctx);
            }
            return;
        }
        self.keeper.poll();
        if self.recovering.is_some() || self.flush_wanted || !self.keeper.settled() {
            return;
        }
        // A question about a temp is answered first (the Save's record holds it).
        if self.asking.is_some() || self.answering.is_some() {
            return;
        }
        self.queued = None;
        let (encoder, landing) = self.doc.save_encoder();
        self.save_landing = landing;
        let file = self.file.clone();
        let kept = self.kept_temp.take();
        let (copy, save_as) = match kind {
            JobKind::Save { .. } => (false, false),
            JobKind::SaveCopy { .. } => (true, false),
            JobKind::SaveAs { .. } => (false, true),
        };
        // The edits the Save's record names (07 §3.1): those the journal holds now.
        let take = self
            .doc
            .journal_edits()
            .filter(|ops| !ops.is_empty() && self.doc.unsaved())
            .map(|ops| self.take(ops));
        let (slot, saving) = (self.keeper.slot(), file::Saving::new());
        self.saving = saving.clone();
        self.save_spot = self.doc.spot();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = if save_as {
                encoder().map(JobDone::Encoded)
            } else {
                let mut file = file.lock().unwrap();
                let result = if copy {
                    encoder().and_then(|enc| {
                        file.save_copy(&enc.bytes)
                            .map(|path| JobDone::Copy(path, enc.not_kept))
                    })
                } else {
                    file.kept_temp = kept;
                    let mut journal = slot.lock().unwrap_or_else(|p| p.into_inner());
                    let saved = file
                        .save_kept(encoder, &mut journal, take.as_ref(), &saving)
                        .map(JobDone::Saved);
                    // Said with the result, while the journal is still this worker's.
                    saving
                        .set_pending(journal.as_ref().is_some_and(|j| j.pending_save().is_some()));
                    saved
                };
                drop(file);
                result
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.status = Status::info(SAVING);
        self.job = Some(Job {
            kind,
            rev: self.doc.rev(),
            rx,
        });
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else {
            return;
        };
        let Ok(result) = job.rx.try_recv() else {
            return;
        };
        let job = self.job.take().expect("checked above");
        let result = match result {
            Ok(JobDone::Encoded(encoded)) => {
                if std::mem::take(&mut self.close_when_done) {
                    // Closing was asked for meanwhile: that, not Save As.
                    self.saves_ended += 1;
                    self.status = Status::default();
                    if self.doc.unsaved() {
                        self.prompt = true;
                    } else {
                        self.close_ok = true;
                        super::request_close(ctx);
                    }
                    return;
                }
                let close_after = matches!(job.kind, JobKind::SaveAs { close_after: true });
                return self.open_save_as(encoded, job.rev, close_after);
            }
            // A file at the temp path of an earlier cut-off Save: nothing was written, and the
            // Save waits in its queue for the answer (Remove it, Keep it), then goes on.
            Ok(JobDone::Saved(Saved::Ask(left))) => {
                self.status = Status::info(ASKED);
                self.asking = Some(left);
                self.queued = Some(job.kind);
                return;
            }
            other => other,
        };
        self.saves_ended += 1;
        let (status, shown) = report(&result, &mut self.outcome.lock().unwrap());
        self.status = status;
        self.pending_notices = Some(shown);
        let close_after = match &result {
            Ok(JobDone::Saved(Saved::Written { notes, .. })) => {
                self.doc.mark_saved_at(job.rev, self.save_spot);
                self.doc.landed(&self.save_landing);
                self.landed();
                self.pending = None;
                self.pending_landing = None;
                matches!(job.kind, JobKind::Save { close_after: true }) && notes.is_empty()
            }
            Ok(JobDone::Copy(..)) => {
                self.doc.mark_copied(job.rev);
                matches!(job.kind, JobKind::SaveCopy { close_after: true })
            }
            // An earlier Save of this session, its outcome unknown then, had landed: the file
            // is that Save's picture (07 §3.1); nothing was written again.
            Ok(JobDone::Saved(Saved::Found { .. })) => {
                match self.pending.take() {
                    // Only the revision that Save took is saved: edits made since stay
                    // unsaved, kept against the file it wrote — whose bytes it left.
                    Some((rev, spot)) => {
                        self.doc.mark_saved_at(rev, spot);
                        if let Some(landing) = self.pending_landing.take() {
                            self.doc.landed(&landing);
                        }
                    }
                    // Which revision landed is not known here: nothing is called saved, and no
                    // operations on the file make the picture any more.
                    None => self.doc.unbase(),
                }
                self.landed();
                // Edits made since that Save are against the file it wrote now: kept so at once.
                self.kept_rev = u64::MAX;
                self.keep_now();
                false
            }
            _ => {
                // Unknown: its record stays, and the next Save reconciles it first — that Save's
                // revision is what a later "landed" saves.
                if self.saving.pending() && self.saving.began() {
                    // This Save's own record: its revision is the one a later "landed" saves.
                    self.pending = Some((job.rev, self.save_spot));
                    self.pending_landing = Some(self.save_landing.clone());
                    // It may have landed: no picture is known to be the file's until it is
                    // found (the journal keeps its edits against the file as before).
                    self.doc.file_unknown();
                } else if self.saving.pending() {
                    // An earlier Save's record stays (this one was refused before beginning
                    // its own): that Save's revision still is.
                } else {
                    self.pending = None;
                    self.pending_landing = None;
                    self.doc.file_known();
                }
                false
            }
        };
        // An edit made while the save ran is not in what it wrote.
        let newer = self.doc.rev() != job.rev;
        let waited = std::mem::take(&mut self.close_when_done);
        if (close_after && !newer) || (waited && !self.doc.unsaved()) {
            self.close_ok = true;
            super::request_close(ctx);
        } else if close_after || waited {
            // Closing was asked for, but the save did not land or the picture changed since it
            // started: say so first (the status is cut to one line) and ask what to do.
            if close_after && newer {
                self.status =
                    Status::info(format!("newer edits are not saved · {}", self.status.text));
            }
            self.prompt = true;
        }
    }

    /// A Save landed: the file is another now — what the journal's edits are against, and what
    /// the rows' Restore is checked against again.
    fn landed(&mut self) {
        // The view set's receipt (08 D25): the file is another, whatever the window does next.
        self.saves_landed += 1;
        self.basis = self.file.lock().unwrap().basis();
        self.keeper.retired();
        for row in &mut self.rows {
            file::recheck(&self.basis, row);
        }
    }

    /// The Save As modal (07 §7) over the encoder's output, its field in the download folder.
    fn open_save_as(&mut self, encoded: Encoded, rev: u64, close_after: bool) {
        // An encode that ran while the window became a file at a revision: no modal to save it.
        if self.at_revision.is_some() {
            return self.status = Status::error(format!("cannot save: {AT_A_REVISION}"));
        }
        let name = self.name.clone();
        let bytes = Arc::new(encoded.bytes);
        let job = save_as::Job {
            name,
            size: save_as::Size::Exact(bytes.len() as u64),
            // Nothing moves over the network: the output is in memory, the target local.
            rate: None,
            producer: Box::new(file::Output(bytes, self.save_as_hold.clone())),
        };
        let modal =
            save_as::SaveAs::new(job, &self.save_as_folder, Box::new(binary::NativeChooser));
        self.status = Status::info("Save As…");
        self.saving_as = Some(SavingAs {
            modal,
            rev,
            close_after,
            not_kept: encoded.not_kept,
        });
    }

    /// One pass of the Save As modal while it is open; once a save lands the edits are
    /// somewhere, as after a Save copy (07 §7 "What it counts as"), and a close waiting for it
    /// goes ahead.
    fn save_as_pass(&mut self, ctx: &egui::Context) {
        let Some(open) = &mut self.saving_as else {
            return;
        };
        // Where Save As starts writing is the modal's pass: a file at a revision has none — a
        // modal not writing yet goes (one already writing finishes).
        if self.at_revision.is_some() && !open.modal.busy() {
            self.saving_as = None;
            self.saves_ended += 1;
            return;
        }
        let ended = open.modal.show(ctx);
        let busy = open.modal.busy();
        match ended {
            Some(save_as::Ended::Saved { line, notes, .. }) => {
                self.saves_ended += 1;
                let open = self.saving_as.take().expect("open");
                self.doc.mark_copied(open.rev);
                self.status = Status::info(line);
                self.pending_notices = Some(notes.into_iter().chain(open.not_kept).collect());
                let waited = std::mem::take(&mut self.close_when_done);
                if open.close_after || waited {
                    if self.doc.unsaved() {
                        self.prompt = true;
                    } else {
                        self.close_ok = true;
                        super::request_close(ctx);
                    }
                }
            }
            Some(save_as::Ended::Closed) => {
                self.saves_ended += 1;
                self.saving_as = None;
                self.close_when_done = false;
                self.status = Status::info("Save As closed: nothing was saved");
            }
            // A close asked for while it wrote waits for it; a write that did not land keeps
            // the window, and the modal says why.
            None if !busy => self.close_when_done = false,
            None => {}
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        use super::{command_key, plain_key};
        if self.prompt || self.saving_as.is_some() {
            return;
        }
        // `F` and Esc leave full screen before any other Esc meaning (08 §4a): a running Save
        // goes on, the rectangle stays, the viewer stays.
        // Esc leaves the span (17 §4) first, then full screen.
        if zoom::pressed_once(ctx, Key::F, egui::Modifiers::NONE) {
            self.set_full(!self.full);
        } else if self.full && plain_key(ctx, Key::Escape) {
            match self.span {
                true => self.span = false,
                false => self.set_full(false),
            }
        }
        // `Shift+F`: full screen over every display, and back to the window's own (17 §4).
        match super::display::span_key(ctx, self.span) {
            Some(SpanKey::On(said)) => {
                self.set_full(true);
                self.span = self.full;
                if self.span {
                    self.status = said;
                }
            }
            Some(SpanKey::Off) => self.span = false,
            Some(SpanKey::Said(said)) => self.status = said,
            None => {}
        }
        // `N` / `Shift+N`: the window, or its full screen, to the next / previous display (17 §4).
        if let Some(said) = super::display::keys_with(ctx, self.full, self.span) {
            self.status = said;
        }
        // Esc stops a Save before its rename (07 §10), in a window of its own and hosted in the
        // file browser alike — the viewer stays; a rectangle drawn waits. Leaving the viewer or
        // closing the window during a Save still waits for it: only Esc stops one.
        let saving = matches!(
            self.job,
            Some(Job {
                kind: JobKind::Save { .. },
                ..
            })
        );
        if saving && plain_key(ctx, Key::Escape) && !self.saving.cancel() {
            self.status = Status::info("the file is being replaced: it cannot be stopped now");
        }
        // A Save still in its queue (waiting for the journal, or for an answer): Esc drops it —
        // nothing was sent. A question stays with its record, asked by the next Save.
        if self.job.is_none() && self.queued.is_some() && plain_key(ctx, Key::Escape) {
            self.queued = None;
            self.saves_ended += 1;
            if self.answering.is_none() {
                self.asking = None;
            }
            self.status = Status::info(STOPPED);
            if std::mem::take(&mut self.close_when_done) && self.doc.unsaved() {
                self.prompt = true;
            }
        }
        // Before Cmd/Ctrl+S: egui's own check would take Alt+Cmd/Ctrl+S for it (07 §7).
        if save_as::pressed(ctx) {
            self.start(ctx, JobKind::SaveAs { close_after: false });
        }
        if command_key(ctx, Key::Z, true) {
            self.redo();
        } else if command_key(ctx, Key::Z, false) {
            self.undo();
        }
        if command_key(ctx, Key::S, true) {
            self.start(ctx, JobKind::SaveCopy { close_after: false });
        } else if command_key(ctx, Key::S, false) {
            self.start(ctx, JobKind::Save { close_after: false });
        }
        // F5 is PC Shell's Save, as Cmd/Ctrl+S — a plain key: not while a field (the block
        // size) has the typing.
        if !ctx.egui_wants_keyboard_input() && super::hex::bare_key(ctx, Key::F5) {
            self.start(ctx, JobKind::Save { close_after: false });
        }
        // `R` / `L` turn a quarter clockwise / counter-clockwise (VW-orient) — exactly these:
        // Shift+L is the video's loop, and a held key turns once.
        if zoom::pressed_once(ctx, Key::R, egui::Modifiers::NONE) {
            self.turn(1);
        }
        if zoom::pressed_once(ctx, Key::L, egui::Modifiers::NONE) {
            self.turn(3);
        }
        if plain_key(ctx, Key::C) {
            self.crop();
        }
        if plain_key(ctx, Key::P) {
            self.pixelize();
        }
        if self.sel.is_set() && plain_key(ctx, Key::Escape) {
            self.sel.clear();
        }
        // `0` contain ↔ fill, `A` 100 % — and 1 in a window of its own, which has no views (08
        // D12, D24) — `+` / `-` a step (08 §4a). Not in a span: it shows the whole picture.
        if let Some(room) = self.room.filter(|_| !self.span) {
            let (one, shape) = (!super::hosted(ctx), self.bounds());
            zoom::keys(ctx, &mut self.view, room, shape, one);
        }
        // ← / → the folder's previous / next image (08 §4a): its host opens it. Shift and Alt
        // with them are other keys.
        for (key, step) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
            if zoom::exactly(ctx, key, egui::Modifiers::NONE) {
                self.step = Some(step);
            }
        }
    }

    /// Full screen on or off (08 §4a). Not while a row asks something (an earlier session's
    /// journal, an interrupted Save's file): its answer is on the rows full screen hides.
    fn set_full(&mut self, on: bool) {
        if on && (!self.rows.is_empty() || self.asking.is_some()) {
            self.status = Status::info("answer the row below first");
            return;
        }
        self.full = on;
        self.span &= on;
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let editable = self.doc.read_only.is_none();
        let has_rect = self.rect().is_some();
        let busy = self.edits_held();
        // Wraps on a narrow window so Save stays reachable; its height depends only on the
        // window width (button labels never change, nothing in it comes and goes — the busy
        // spinner is in the status bar), so it cannot move the image mid-drag.
        ui.horizontal_wrapped(|ui| {
            let why = if busy {
                SAVING
            } else {
                "draw a rectangle on the image first"
            };
            if ui
                .add_enabled(editable && has_rect && !busy, egui::Button::new("Crop  C"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.crop();
            }
            if ui
                .add_enabled(
                    editable && has_rect && !busy,
                    egui::Button::new("Pixelize  P"),
                )
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.pixelize();
            }
            ui.add_enabled(
                editable,
                egui::Slider::new(&mut self.block, 2..=128)
                    .text("block px")
                    .logarithmic(true),
            );
            ui.separator();
            if ui
                .add_enabled(self.doc.can_undo() && !busy, egui::Button::new("Undo"))
                .on_hover_text("⌘/Ctrl+Z")
                .clicked()
            {
                self.undo();
            }
            if ui
                .add_enabled(self.doc.can_redo() && !busy, egui::Button::new("Redo"))
                .on_hover_text("⇧⌘/Shift+Ctrl+Z")
                .clicked()
            {
                self.redo();
            }
            ui.separator();
            let reason = self.doc.read_only.clone().unwrap_or_default();
            let save = ui
                .add_enabled(
                    editable && !busy && self.doc.dirty() && self.can_replace,
                    egui::Button::new("Save"),
                )
                .on_hover_text("⌘/Ctrl+S — overwrites the original after a local backup")
                .on_disabled_hover_text(if !reason.is_empty() {
                    &reason
                } else if !self.can_replace {
                    CANNOT_REPLACE
                } else {
                    "no changes to save"
                });
            if save.clicked() {
                self.start(&ctx, JobKind::Save { close_after: false });
            }
            let copy = ui
                .add_enabled(editable && !busy, egui::Button::new("Save copy"))
                .on_hover_text("⇧⌘/Shift+Ctrl+S — a new <name>.edited file next to the original")
                .on_disabled_hover_text(&reason);
            if copy.clicked() {
                self.start(&ctx, JobKind::SaveCopy { close_after: false });
            }
        });
    }

    /// The second toolbar row: how Cmd/Ctrl+V lays a picture into the rectangle, and the
    /// background and text colours. One line from the smallest window up, and the same for the
    /// whole session (the transparent choice depends only on the image's pixel type), so it
    /// never moves the image.
    fn paste_row(&mut self, ui: &mut egui::Ui) {
        use egui::color_picker::{color_edit_button_srgba, Alpha};
        let editable = self.doc.read_only.is_none();
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                // Narrow swatches and no separators: the row, transparent choice included,
                // fits the smallest window (480 px).
                ui.spacing_mut().interact_size.x = 24.0;
                ui.label("Paste")
                    .on_hover_text("⌘/Ctrl+V: how a picture fills the rectangle");
                for (fit, label, hint) in [
                    (clip::Fit::Stretch, "Stretch", "scaled to the rectangle"),
                    (
                        clip::Fit::Fit,
                        "Fit",
                        "scaled to fit inside it, aspect kept; the rest gets the background",
                    ),
                    (
                        clip::Fit::OneToOne,
                        "1:1",
                        "unscaled at its top-left, cut off at its edges",
                    ),
                ] {
                    if super::chrome::choice(ui, self.fit == fit, label)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.fit = fit;
                    }
                }
                ui.label("Background");
                color_edit_button_srgba(ui, &mut self.background, Alpha::Opaque)
                    .on_hover_text("what ⌘/Ctrl+X leaves, and what Fit puts around a picture");
                if self.has_alpha {
                    ui.checkbox(&mut self.transparent, "transparent");
                }
                ui.label("Text");
                color_edit_button_srgba(ui, &mut self.text_colour, Alpha::Opaque)
                    .on_hover_text("the colour of pasted text");
            });
        });
    }

    /// The status row while a Save runs: why nothing can be edited, where the Save is, and how
    /// to stop it (07 §10).
    fn progress(&mut self) {
        let saving = matches!(
            self.job,
            Some(Job {
                kind: JobKind::Save { .. },
                ..
            })
        );
        if saving && !self.status.error {
            // Whether Esc can still stop it decides the words: a refused Esc stays said.
            let stop = if self.saving.cancelled() {
                "stopping…".to_string()
            } else if self.saving.stoppable() {
                format!("{}… · Esc stops it", self.saving.word())
            } else {
                format!("{}… · it can no longer be stopped", self.saving.word())
            };
            self.status = Status::info(format!("{SAVING} · {stop}"));
        }
    }

    /// `SOPEN_KEYS` (a receipt hook): the next key, once the window has settled, as the owner's
    /// own key or typing in this pass.
    fn play(&mut self, ctx: &egui::Context) {
        if self.script_gap > 0 {
            self.script_gap -= 1;
            ctx.request_repaint();
            return;
        }
        if self.script.is_empty() || !self.settled() {
            return;
        }
        let Some(step) = self.script.pop_front() else {
            return;
        };
        self.script_gap = 2;
        if let super::browser::Play::Drag(delta) = step {
            super::queue_drag(ctx, delta);
            self.script_gap = super::DRAG_STEPS + 2;
            return;
        }
        ctx.input_mut(|i| match step {
            super::browser::Play::Drag(_) => {}
            super::browser::Play::Text(text) => i.events.push(egui::Event::Text(text)),
            super::browser::Play::Key(key, modifiers) => {
                for pressed in [true, false] {
                    i.events.push(egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                }
            }
            // A key that types, as the keyboard sends it (`typed:`): the key, its text, its
            // release.
            super::browser::Play::Typed(key, text) => {
                let event = |pressed| egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                i.events
                    .extend([event(true), egui::Event::Text(text), event(false)]);
            }
        });
        ctx.request_repaint();
    }

    /// Nothing is running: painted, no save or write of the journal under way, the look for
    /// earlier sessions' journals back, and the Save As modal (if open) not writing.
    fn settled(&self) -> bool {
        self.painted
            && self.job.is_none()
            && self.queued.is_none()
            && self.removing.is_none()
            // A file at a revision waits on no generation: none is taken after the flag.
            && (self.at_revision.is_some() || self.keeper.settled())
            && self.recovering.is_none()
            && self.saving_as.as_ref().is_none_or(|s| !s.modal.busy())
            // `restore=1`: not before the listing is back and its first row's Restore pressed —
            // keys played after it act on the restored picture.
            && !(self.restore_first && (!self.listed || !self.rows.is_empty()))
    }

    /// `zoom` is the previous pass's (the image is laid out after the bar).
    /// One line whatever it says (see [`super::one_line`]): the image above must not move. The
    /// busy spinner sits here, before "saving…", rather than in the wrapping toolbar: kept out
    /// of sight there, its slot wrapped alone onto an empty second row at some widths.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let zoom = self.zoom;
        let (w, h) = self.doc.size();
        ui.horizontal(|ui| {
            ui.monospace(format!(
                "{w}×{h} {} · {}{}",
                format_name(self.doc.format),
                self.view.said(zoom),
                turned_text(self.doc.turned())
            ));
            if let Some([x, y, rw, rh]) = self.rect() {
                ui.separator();
                ui.monospace(format!("rect {x},{y} {rw}×{rh}"));
            }
            if self.doc.unsaved() {
                ui.separator();
                // Where the edits are kept (07 §3), cut to half the bar so the status beside it
                // keeps room; whole on hover.
                let (line, colour) = self.keep_line(ui);
                let room = (ui.available_width() / 2.0).max(160.0);
                let height = ui.text_style_height(&egui::TextStyle::Body);
                ui.allocate_ui(Vec2::new(room, height), |ui| {
                    super::one_line(ui, &line, colour)
                });
            }
            ui.separator();
            if self.job.is_some()
                || (self.queued.is_some() && self.asking.is_none())
                || self.saving_as.as_ref().is_some_and(|s| s.modal.busy())
            {
                // No taller than the status text beside it, so the bar keeps its height.
                let size = ui.text_style_height(&egui::TextStyle::Body);
                ui.add(egui::Spinner::new().size(size));
            }
            self.status.show(ui);
        });
    }

    /// The status bar's words for unsaved edits: where the journal keeps them (07 §3).
    fn keep_line(&self, ui: &egui::Ui) -> (String, Color32) {
        let at = self.keeper.dir().map(binary::tilde).unwrap_or_default();
        match self.keeper.status() {
            journal::Keep::Clean => ("unsaved changes".to_string(), ui.visuals().text_color()),
            keep @ journal::Keep::NotKept(_) => (keep.line(&at), ui.visuals().error_fg_color),
            keep => (keep.line(&at), ui.visuals().text_color()),
        }
    }

    fn texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
        // Another context's texture (a switch, 10 §7.2) is let go: it is made here from the
        // picture.
        if self.tex_in != textures_of(ctx) {
            self.tex = None;
        }
        if self.tex_rev != Some(self.doc.look()) || self.tex.is_none() {
            let max = ctx.input(|i| i.max_texture_side) as u32;
            let (w, h) = self.doc.size();
            // A picture bigger than the GPU's texture limit is shown downscaled; edits still
            // address the full-resolution pixels. A preview shows the picture made for it.
            let fitted = self.shown.as_ref().filter(|_| self.preview);
            let shown = if let Some(fitted) = fitted {
                fitted.clone()
            } else if w > max || h > max {
                self.doc.img.thumbnail(max, max).to_rgba8()
            } else {
                self.doc.img.to_rgba8()
            };
            let ci = egui::ColorImage::from_rgba_unmultiplied(
                [shown.width() as usize, shown.height() as usize],
                shown.as_raw(),
            );
            let options = egui::TextureOptions {
                magnification: egui::TextureFilter::Nearest,
                ..egui::TextureOptions::LINEAR
            };
            match &mut self.tex {
                Some(tex) => tex.set(ci, options),
                None => {
                    self.tex = Some(ctx.load_texture("image", ci, options));
                    self.tex_in = textures_of(ctx);
                }
            }
            self.tex_rev = Some(self.doc.look());
        }
        self.tex.as_ref().expect("just set").id()
    }

    /// The picture a terminal draws (10 §8, TP-kitty): the preview's [`fitted`] one, else the
    /// image — at most [`PREVIEW_SIDE`] on its longer side, as the preview's (the terminal scales
    /// it to its region's pixels) — made again only when the picture changes (an edit's revision,
    /// the hand-over); its key is the file's, this window's generation's and that revision's — a
    /// file read again is another window, whose revisions start at 0 again, and may hold other
    /// pixels.
    fn terminal_picture(&mut self) -> super::cells::Picture {
        let fitted = self.preview && self.shown.is_some();
        let rev = self.doc.look();
        match &self.in_terminal {
            Some((r, f, picture)) if *r == rev && *f == fitted => return picture.clone(),
            _ => {}
        }
        let pixels = match self.shown.as_ref().filter(|_| fitted) {
            Some(shown) => shown.clone(),
            None => {
                let (w, h) = self.doc.size();
                match w > PREVIEW_SIDE || h > PREVIEW_SIDE {
                    true => self
                        .doc
                        .img
                        .thumbnail(PREVIEW_SIDE, PREVIEW_SIDE)
                        .to_rgba8(),
                    false => self.doc.img.to_rgba8(),
                }
            }
        };
        let mut hasher = std::hash::DefaultHasher::new();
        let made = (&self.title, self.generation, rev, fitted);
        std::hash::Hash::hash(&made, &mut hasher);
        let picture = super::cells::Picture {
            key: std::hash::Hasher::finish(&hasher),
            pixels: Arc::new(pixels),
        };
        self.in_terminal = Some((rev, fitted, picture.clone()));
        picture
    }

    /// [`ImageWindow::central`] in a terminal (TP-kitty): the frame and the black inside it in
    /// cells, and the picture a region ([`super::cells::picture`]) — the terminal draws it there,
    /// or shows its hand-off box — filling the inside in the view, fitted to it with its aspect
    /// (on the 8 × 16 cell, rounded to whole cells, centred) in a preview. No zoom, pan or
    /// selection: those are the window's (`crop and pixelize: F12 in the window`). Returns the
    /// zoom the window would show at this size, fitted.
    fn central_cells(&mut self, ui: &mut egui::Ui) -> f32 {
        use super::cells::{self, Buffer, Cells, Grid, Pen};
        let p = super::chrome::PALETTE;
        let grid = Grid::over(ui.max_rect());
        let all = grid.all();
        let mut buf = Buffer::empty(all);
        // Full screen (08 §4a): the picture fills the terminal but its status row, no frame.
        let inner = match self.full && !self.preview {
            true => all,
            // Single-lined in a preview: it does not have the keyboard.
            false => cells::frame(&mut buf, all, TITLE, !self.preview),
        };
        cells::fill(&mut buf, inner, Pen::new(p.text, p.picture_back));
        let painter = ui.painter_at(grid.rect(all));
        cells::paint(&painter, grid.origin, &buf, None);
        let src = self.bounds();
        let room = grid.rect(inner).size();
        let fit = (room.x / src.x).min(room.y / src.y);
        // A frame with no inside (its grid two cells or less either way: a tiny terminal) shows
        // no picture, and nothing is fitted into it.
        if !inner.is_empty() {
            let at = match self.preview {
                false => inner,
                true => {
                    let whole = |v: f32, cell: f32, n: u16| ((v / cell).round() as u16).clamp(1, n);
                    let w = whole(src.x * fit, super::chrome::CELL.x, inner.width);
                    let h = whole(src.y * fit, super::chrome::CELL.y, inner.height);
                    let (x, y) = (inner.width - w, inner.height - h);
                    Cells::new(inner.x + x / 2, inner.y + y / 2, w, h)
                }
            };
            let picture = self.terminal_picture();
            cells::picture(&painter, grid.origin, at, picture);
        }
        self.painted = true;
        fit * ui.ctx().pixels_per_point()
    }

    /// [`ImageWindow::status_bar`] in a terminal (TP-kitty): its row in cells — the size and
    /// format, the rectangle, where unsaved edits are kept, the status — one line, `·` between,
    /// in the error colour when the status or the keeping is an error. No zoom: the terminal
    /// scales the picture to its region by its own cell's pixels, which the window does not know.
    fn status_cells(&mut self, ui: &mut egui::Ui) {
        let (w, h) = self.doc.size();
        let mut parts = vec![format!(
            "{w}×{h} {}{}",
            format_name(self.doc.format),
            turned_text(self.doc.turned())
        )];
        if let Some([x, y, rw, rh]) = self.rect() {
            parts.push(format!("rect {x},{y} {rw}×{rh}"));
        }
        let mut error = self.status.error;
        if self.doc.unsaved() {
            let (line, colour) = self.keep_line(ui);
            error |= colour == ui.visuals().error_fg_color;
            parts.push(line);
        }
        if !self.status.text.is_empty() {
            parts.push(self.status.text.clone());
        }
        let status = Status {
            text: parts.join(" · "),
            error,
        };
        super::chrome::status_panel_cells(ui, "status", &status);
    }

    /// What a terminal shows in place of the toolbar (TP-kitty): the one row that says where the
    /// edits are, until the image window's chrome is cells (10 §17's X6-image).
    fn terminal_note(ui: &mut egui::Ui) {
        egui::Panel::top("tools")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .resizable(false)
            .exact_size(super::chrome::CELL.y)
            .show(ui, |ui| {
                super::chrome::status_cells(ui, &Status::info(CROP_IN_THE_WINDOW))
            });
    }

    fn central(&mut self, ui: &mut egui::Ui) -> f32 {
        let ctx = ui.ctx().clone();
        // The window's frame; the picture on black inside it — full screen, on black over all of
        // the room (08 §4a).
        let outer = ui.max_rect();
        let panel = match self.full && !self.preview {
            true => outer,
            // Single-lined in a preview: it does not have the keyboard.
            false => super::chrome::frame(&ui.painter_at(outer), outer, TITLE, !self.preview),
        };
        let src = self.bounds();
        // A preview takes no click, drag or wheel and is always contained: it is only looked at.
        let sense = if self.preview {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let resp = ui.allocate_rect(panel, sense);
        let view = match self.preview {
            true => View::default(),
            // A span shows the whole picture: no zoom or move there (17 §4).
            false if self.span => self.view,
            false => {
                // Full screen has no rectangle: a plain drag moves the picture there.
                zoom::navigate(&mut self.view, ui, &resp, panel, src, self.full);
                self.view
            }
        };
        self.room = Some(panel.size());
        let tex = self.texture(&ctx);
        // Spanning (17 §4): this display's slice of the picture laid over every display.
        let spanned = (self.span && !self.preview)
            .then(|| super::display::spanned(&ctx, tex, src))
            .flatten();
        let map = match spanned {
            Some(disp) => Map { disp, src },
            None => view.map(panel, src, src),
        };
        let scale = map.scale();
        let painter = ui.painter_at(panel);
        painter.rect_filled(panel, 0.0, super::chrome::PALETTE.picture_back);
        painter.image(
            tex,
            map.disp,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        let covered = self.prompt || self.saving_as.is_some();
        if self.doc.read_only.is_none() && !covered && !self.preview && !self.full {
            self.sel.handle(ui, &resp, map);
        }
        self.sel.draw(&painter, map);
        self.map = Some(map);
        self.painted = true;
        scale * ctx.pixels_per_point()
    }

    fn close_prompt(&mut self, ctx: &egui::Context) {
        // A file at a revision has nothing to ask about (its Discard removes the journal).
        if self.at_revision.is_some() {
            self.prompt = false;
        }
        if !self.prompt {
            return;
        }
        let id = egui::Id::unique("unsaved");
        let modal = super::chrome::dialog(ctx, id, "Unsaved changes", |ui| {
            ui.set_width(360.0);
            ui.label(format!(
                "Save the changes to {} before closing?",
                self.title
            ));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if self.can_replace && ui.button("Save").clicked() {
                    self.prompt = false;
                    self.start(ctx, JobKind::Save { close_after: true });
                }
                if !self.can_replace && ui.button("Save copy").clicked() {
                    self.prompt = false;
                    self.start(ctx, JobKind::SaveCopy { close_after: true });
                }
                // The window closes only once that save has landed (07 §10).
                if ui.button("Save As…").clicked() {
                    self.prompt = false;
                    self.start(ctx, JobKind::SaveAs { close_after: true });
                }
                let discard = ui.button("Discard");
                let discard = match self.keeper.dir() {
                    Some(dir) => discard
                        .on_hover_text(format!("deletes the kept edits at {}", binary::tilde(dir))),
                    None => discard,
                };
                if discard.clicked() {
                    self.discard_edits();
                    super::request_close(ctx);
                }
                if ui.button("Cancel").clicked() {
                    self.prompt = false;
                }
            });
        });
        if modal.should_close() {
            self.prompt = false;
        }
    }
}

/// The rows the window must have read whole (read-only, what Save will not keep, notices), in
/// a terminal (TP-kitty; the media window's too, X7-video): rows of cells at the bottom, wrapped
/// by cells at the row's width, each line in its colour.
pub(super) fn disclosure_cells(ui: &mut egui::Ui, lines: &[(String, Color32)]) {
    use super::cells::{self, Buffer, Grid, Pen};
    let p = super::chrome::PALETTE;
    let cols = Grid::over(ui.max_rect()).cols;
    let room = usize::from(cols.saturating_sub(2)).max(1);
    let rows: Vec<(String, Color32)> = (lines.iter())
        .flat_map(|(line, colour)| {
            let wrapped = super::browser::ops::dialog::wrap(line, room);
            wrapped.into_iter().map(|row| (row, *colour))
        })
        .collect();
    let height = rows.len() as f32 * super::chrome::CELL.y;
    egui::Panel::bottom("disclosures")
        .frame(egui::Frame::NONE)
        .show_separator_line(false)
        .resizable(false)
        .exact_size(height)
        .show(ui, |ui| {
            let grid = Grid::over(ui.max_rect());
            let mut buf = Buffer::empty(grid.all());
            cells::fill(&mut buf, grid.all(), Pen::new(p.text, p.back));
            for (y, (row, colour)) in (0..grid.rows).zip(&rows) {
                cells::put(&mut buf, 1, y, row, room, Pen::new(*colour, p.back));
            }
            cells::paint(
                &ui.painter_at(grid.rect(grid.all())),
                grid.origin,
                &buf,
                None,
            );
        });
}

impl ImageWindow {
    /// Discard (07 §10): the one way out that does not keep the journal (07 §3) — this
    /// session's, the one its keeper holds, removed — and the window closes without asking. A
    /// Save whose outcome is unknown keeps its record in it, without the edits
    /// ([`file::Keeper::remove`]).
    fn discard_edits(&mut self) {
        self.prompt = false;
        if let Err(e) = self.keeper.remove() {
            eprintln!("sopen: {e:#}");
        }
        self.close_ok = true;
    }
}

impl super::Window for ImageWindow {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        // In a terminal (TP-kitty) the frame, the rows and the status row are cells and the
        // picture a region; the toolbar is one row saying where its edits are.
        let terminal = super::in_terminal(&ctx);
        if self.preview {
            // What was on its way as Esc made the window the browser's preview (M40-esc) comes in
            // here too: the look for earlier sessions' journals, a Remove it, and the generation
            // whose end takes the dropped edits' journal with it (07 §3) — the last not for a file
            // at a revision ([`ImageWindow::keep`]).
            self.poll_recovery();
            self.poll_removal();
            if self.at_revision.is_none() {
                self.keeper.poll();
            }
            // The picture alone, fitted (02 §4.2): no keys, clipboard, toolbars, rows or prompt.
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    self.zoom = match terminal {
                        true => self.central_cells(ui),
                        false => self.central(ui),
                    }
                });
            return;
        }
        // The journals earlier sessions left, on the first pass as the image window.
        self.list_journals(&ctx);
        self.poll_recovery();
        self.poll_removal();
        self.play(&ctx);
        if std::mem::take(&mut self.ask_close) {
            // `SOPEN_STATE` `close=ask`: as if closing were asked for (the prompt's receipt).
            self.close_requested();
        }
        if ctx.input(|i| i.events.contains(&egui::Event::WindowFocused(false))) {
            // Focus loss writes the journal at once (07 §3).
            self.keep_now();
        }
        if !std::mem::replace(&mut self.waking, true) {
            let wake = ctx.clone();
            self.keeper.set_wake(move || wake.request_repaint());
        }
        self.poll_job(&ctx);
        self.poll_answer(&ctx);
        self.launch(&ctx);
        self.keys(&ctx);
        self.clipboard(&ctx);
        self.progress();
        // A display a move went to is named for a while (17 §4).
        super::display::expire(&ctx, &mut self.status);
        // A row that asks something came up (an interrupted Save's file): full screen gives way
        // to it, as `F` does not go full screen over one.
        if self.full && (!self.rows.is_empty() || self.asking.is_some()) {
            self.full = false;
        }
        // The span goes with full screen, in a terminal (F12 back to one: the window's), and
        // where one display is left of the list (17 §4).
        if self.span && !super::display::span_holds(&ctx) {
            self.status = Status::info(super::display::ONE_DISPLAY);
            self.span = false;
        }
        self.span &= self.full && !terminal;
        // Full screen (08 §4a): asked for again in every pass that keeps it — over every display
        // while it spans (17 §4).
        if self.full {
            super::full_screen(&ctx, super::Display::spanning(self.span));
        }
        let full = self.full;
        if full {
            // The picture over the whole screen: no toolbar or F-key row, its one status row.
        } else if terminal {
            Self::terminal_note(ui);
        } else {
            egui::Panel::top("tools").show(ui, |ui| {
                ui.add_space(3.0);
                self.toolbar(ui);
                self.paste_row(ui);
                ui.add_space(1.0);
            });
        }
        // The F-key row, the window's last (on its own: the browser around it has the row);
        // full screen hides it, and its F1 and F3 still act.
        super::own_keys_with(ui, super::chrome::IMAGE_KEYS, || key_lines(true), !full);
        // A report that lands while the button is down (a drag, or a press that may become one)
        // waits until it is let go: its row would move the image under the pointer.
        let held = self.sel.dragging() || ctx.input(|i| i.pointer.primary_down());
        if !held {
            if let Some(next) = self.pending_notices.take() {
                self.notices = next;
            }
        }
        if terminal {
            self.status_cells(ui);
        } else {
            egui::Panel::bottom("status").show(ui, |ui| {
                ui.add_space(2.0);
                self.status_bar(ui);
                ui.add_space(2.0);
            });
        }
        let warn = ui.visuals().warn_fg_color;
        let error = ui.visuals().error_fg_color;
        let lines: Vec<(String, Color32)> = match &self.doc.read_only {
            Some(reason) => Some(format!("read-only: {reason}")),
            None => self.doc.not_kept_line(),
        }
        .map(|l| (l, warn))
        .into_iter()
        .chain(
            self.opened
                .iter()
                .chain(&self.notices)
                .map(|n| (n.clone(), error)),
        )
        .collect();
        if full {
            // Full screen: the rows that must be read whole wait for its end.
        } else if !lines.is_empty() && terminal {
            disclosure_cells(ui, &lines);
        } else if !lines.is_empty() {
            egui::Panel::bottom("disclosures").show(ui, |ui| {
                ui.add_space(2.0);
                super::disclosures(ui, &lines);
                ui.add_space(2.0);
            });
        }
        if !self.rows.is_empty() || self.asking.is_some() {
            egui::Panel::bottom("recovery").show(ui, |ui| {
                ui.add_space(2.0);
                self.asked_row(ui);
                self.recovery_rows(ui);
                ui.add_space(2.0);
            });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                self.zoom = match terminal {
                    true => self.central_cells(ui),
                    false => self.central(ui),
                }
            });
        self.save_as_pass(&ctx);
        self.close_prompt(&ctx);
        self.keep(&ctx);
    }

    /// In a terminal its screen is cells, the picture a region (TP-kitty); in a window egui's.
    fn paints_cells_in(&self, ctx: &egui::Context) -> bool {
        super::in_terminal(ctx)
    }

    /// Painted, no save running, and the journal holding the edits on screen (a receipt of
    /// the close prompt or of the recovery rows shows them kept).
    fn ready(&self) -> bool {
        self.settled() && self.script.is_empty() && self.script_gap == 0
    }

    fn keys(&self) -> &'static [super::chrome::FKey] {
        super::chrome::IMAGE_KEYS
    }

    /// Its close prompt or Save As is the view keys' Question (08 §4); full screen keeps its Esc
    /// (08 §4a).
    fn view_state(&mut self) -> crate::view_keys::State {
        if self.prompt || self.saving_as.is_some() {
            crate::view_keys::State::Question
        } else if self.full {
            crate::view_keys::State::FullScreen
        } else {
            crate::view_keys::State::Free
        }
    }

    fn full_screen(&self) -> bool {
        self.full && !self.preview
    }

    fn key_lines(&self) -> Vec<(String, String)> {
        key_lines(false)
    }

    fn take_step(&mut self) -> Option<i8> {
        self.step.take()
    }

    fn kept(&self) -> super::Kept {
        super::Kept {
            full: self.full,
            fill: self.view.fill,
            played: None,
        }
    }

    fn keep(&mut self, kept: super::Kept) {
        self.full = kept.full;
        self.view = View {
            fill: kept.fill,
            ..View::default()
        };
    }

    fn tell(&mut self, line: Status) {
        self.status = line;
    }

    fn saves_landed(&self) -> u64 {
        self.saves_landed
    }

    fn journal_end(&self) -> Option<super::JournalEnd> {
        Some(self.journal_end.clone())
    }

    /// What a switch of views asks or waits for (08 §5): a Save in its queue is one under way.
    fn discard(&mut self) {
        self.discard_edits();
    }

    fn hold(&mut self) -> crate::views::Hold {
        if self.job.is_some() || self.queued.is_some() {
            crate::views::Hold::Saving
        } else if self.doc.unsaved() {
            crate::views::Hold::Unsaved
        } else {
            crate::views::Hold::Clean
        }
    }

    /// A preview (02 §4.2) shows the picture fitted, without bars, and takes no input; `false`
    /// (the hand-over) makes it the image window again, on the picture it already decoded (the
    /// texture is made again at full size).
    fn set_preview(&mut self, on: bool) {
        if self.preview && !on {
            self.tex_rev = None;
            self.shown = None;
        }
        if on {
            self.full = false;
        }
        self.preview = on;
    }

    /// A file at a revision (03 §6.3): its read-only reason is [`AT_A_REVISION`] — the toolbar's
    /// Save and Save copy are off with it on hover, every save and every edit refused with it —
    /// and no journal is kept or looked for. `false` gives the picture its own reason back.
    fn set_read_only(&mut self, read_only: bool) {
        match (read_only, self.at_revision.take()) {
            (true, None) => {
                let own = self.doc.read_only.replace(AT_A_REVISION.to_string());
                self.at_revision = Some(own);
                // Told late (its opener says so before the first pass): an earlier session's
                // rows go unanswered — their Restore, Discard and Remove all write — and so do
                // the close prompt and a Save As not writing yet. A save in its queue is
                // dropped where it would start ([`ImageWindow::launch`]); one already writing
                // finishes.
                self.rows.clear();
                self.recovering = None;
                self.prompt = false;
                if self.saving_as.as_ref().is_some_and(|s| !s.modal.busy()) {
                    self.saving_as = None;
                    self.saves_ended += 1;
                }
            }
            (true, kept) => self.at_revision = kept,
            (false, Some(own)) => {
                // Never reached: nothing tells a file at a revision it is editable again. Were it,
                // a turn on screen would have to be taken back first.
                debug_assert_eq!(self.doc.shown_turn, 0, "a read-only turn on screen");
                self.doc.read_only = own;
            }
            (false, None) => {}
        }
    }

    /// Showing its file's picture and writing nothing — clean, a Save landed, or its edits
    /// dropped by the close prompt's Discard (or kept by Save copy), Undo taking it back to the
    /// file's picture with nothing decoded or read — it is the preview from now on (M40-esc): its
    /// journal goes as a close takes it, the window living on (07 §3); its keys left unplayed,
    /// and what it was told for its run or its close, go.
    fn become_preview(&mut self) -> Option<bool> {
        let busy = self.job.is_some() || self.queued.is_some() || self.saving_as.is_some();
        // Edits nobody answered for are the close prompt's to ask about.
        let asks = self.doc.unsaved() && !self.close_ok;
        if busy || self.prompt || asks || (self.doc.dirty() && !self.doc.back_to_file()) {
            return None;
        }
        if let Err(e) = self.keeper.remove() {
            eprintln!("sopen: {e:#}");
        }
        (self.script, self.script_gap) = (Default::default(), 0);
        (self.close_ok, self.ask_close, self.restore_first) = (false, false, false);
        self.set_preview(true);
        Some(false)
    }

    fn close_requested(&mut self) -> bool {
        if self.close_ok || self.preview {
            return true;
        }
        // A file at a revision has nothing to ask about: nothing of it can be saved anywhere.
        let busy = self.job.is_some() || self.queued.is_some() || self.saving_as.is_some();
        if self.at_revision.is_some() && !busy {
            return true;
        }
        if let Some(open) = &self.saving_as {
            if !open.modal.busy() {
                // Nothing is being written: the modal goes, and closing asks as ever.
                self.saving_as = None;
            }
        }
        let saving_as = self.saving_as.is_some();
        // A save waiting in its queue is one under way: closing waits for it too.
        if self.job.is_some() || saving_as || self.queued.is_some() {
            // Never close mid-write: the window closes once the save has reported. Said in the
            // rows (read whole on a narrow window), after any report still held.
            self.close_when_done = true;
            self.status = Status::info(SAVING);
            let mut next = self
                .pending_notices
                .take()
                .unwrap_or_else(|| self.notices.clone());
            if !next.iter().any(|n| n == CLOSES_AFTER_SAVE) {
                next.push(CLOSES_AFTER_SAVE.to_string());
            }
            self.pending_notices = Some(next);
            return false;
        }
        if !self.doc.unsaved() {
            // The edits are in the file, a copy or a Save As: the journal goes (07 §3) — unless
            // a Save's outcome is unknown, whose record the next open reconciles: it stays,
            // without the edits ([`file::Keeper::remove`]). Whatever holds it now: a generation
            // being written is let finish first, off the window, and the window's opener waits
            // for that end ([`file::Keeper::remove_when_written`]).
            if let Err(e) = self.keeper.remove() {
                eprintln!("sopen: {e:#}");
            }
            return true;
        }
        // Closing writes the journal at once, before it asks (07 §3).
        self.keep_now();
        self.prompt = true;
        false
    }
}

/// The status row's word for the picture's turn from the file's (VW-orient): ` · 90°`, or
/// nothing when it is not turned.
fn turned_text(quarters: u8) -> String {
    match quarters % 4 {
        0 => String::new(),
        q => format!(" · {}°", 90 * u32::from(q)),
    }
}

/// The image window's keys that are not F-keys, for its key help (F1, 08 §4a): the view's,
/// the folder's arrows, the rectangle's. `one`: a window of its own (1 is 100 % there; its last
/// Esc opens the folder, M40-esc).
fn key_lines(one: bool) -> Vec<(String, String)> {
    let mut lines = zoom::key_lines(one);
    let esc = match one {
        true => {
            "Leave full screen; else clear the rectangle; else the file browser on its folder, \
             the bar on this image"
        }
        false => "Leave full screen; else clear the rectangle",
    };
    lines.extend(
        [
            ("← →", "The folder's previous, next image (around the ends)"),
            (
                "Drag",
                "A rectangle (handles resize it, its inside moves it)",
            ),
            ("C · P", "Crop · pixelize the rectangle"),
            (
                "R · L",
                "Turn 90° clockwise · counter-clockwise (an edit; Save writes it)",
            ),
            ("Esc", esc),
        ]
        .map(|(k, w)| (k.to_string(), w.to_string())),
    );
    lines
}

/// A folder's image that does not decode, reached by ← / → (08 §4a): its error in place, on
/// black where the picture would be, and the arrows still moving on — where a file opened by
/// Enter gives way to the hex view (08 D10), whose arrows move its cursor. `F` and Esc are full
/// screen's as in the image window; nothing else is its own.
pub struct Broken {
    title: String,
    why: String,
    full: bool,
    fill: bool,
    step: Option<i8>,
    /// A video or a sound of a media walk's (17 §5): `<` / `>` step on, typed, not ← / →.
    typed: bool,
    /// What the video or sound before it played at (17 §5): given on to the next one.
    played: Option<super::Played>,
    /// What its host told it ([`super::Window::tell`]), after the reason on the status row.
    told: Option<String>,
    /// What `N` / `Shift+N` said (17 §4), after that.
    said: Status,
}

impl Broken {
    pub fn new(title: String, why: String) -> Self {
        Self {
            title,
            why,
            full: false,
            fill: false,
            step: None,
            typed: false,
            played: None,
            told: None,
            said: Status::default(),
        }
    }

    /// A video or a sound a media walk reached that cannot be shown (17 §5): `<` / `>` step on.
    pub fn typed(title: String, why: String) -> Self {
        Self {
            typed: true,
            ..Self::new(title, why)
        }
    }
}

impl super::Window for Broken {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if zoom::pressed_once(&ctx, Key::F, egui::Modifiers::NONE) {
            self.full = !self.full;
        } else if self.full && super::plain_key(&ctx, Key::Escape) {
            self.full = false;
        }
        for (key, step) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
            if !self.typed && zoom::exactly(&ctx, key, egui::Modifiers::NONE) {
                self.step = Some(step);
            }
        }
        if self.typed {
            for c in super::media::typed_steps(&ctx) {
                self.step = Some(if c == '>' { 1 } else { -1 });
            }
        }
        if let Some(said) = super::display::keys(&ctx, self.full) {
            self.said = said;
        }
        super::display::expire(&ctx, &mut self.said);
        if self.full {
            super::full_screen(&ctx, super::Display::Current);
        }
        super::own_keys_shown(ui, &[], !self.full);
        let mut status = match &self.told {
            Some(told) => Status::error(format!("{}: {} · {told}", self.title, self.why)),
            None => Status::error(format!("{}: {}", self.title, self.why)),
        };
        if !self.said.text.is_empty() {
            status.text = format!("{} · {}", status.text, self.said.text);
        }
        if super::in_terminal(&ctx) {
            super::chrome::status_panel_cells(ui, "status", &status);
        } else {
            egui::Panel::bottom("status").show(ui, |ui| {
                ui.add_space(2.0);
                ui.horizontal(|ui| status.show(ui));
                ui.add_space(2.0);
            });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let outer = ui.max_rect();
                let panel = match self.full {
                    true => outer,
                    false => super::chrome::frame(&ui.painter_at(outer), outer, TITLE, true),
                };
                let painter = ui.painter_at(panel);
                let p = super::chrome::PALETTE;
                painter.rect_filled(panel, 0.0, p.picture_back);
                let width = (panel.width() - 16.0).max(super::chrome::CELL.x);
                let said = painter.layout(self.why.clone(), super::chrome::font(), p.error, width);
                painter.galley(panel.center() - said.size() / 2.0, said, p.error);
            });
    }

    fn ready(&self) -> bool {
        true
    }

    fn view_state(&mut self) -> crate::view_keys::State {
        match self.full {
            true => crate::view_keys::State::FullScreen,
            false => crate::view_keys::State::Free,
        }
    }

    fn full_screen(&self) -> bool {
        self.full
    }

    fn take_step(&mut self) -> Option<i8> {
        self.step.take()
    }

    fn kept(&self) -> super::Kept {
        super::Kept {
            full: self.full,
            fill: self.fill,
            played: self.played,
        }
    }

    fn keep(&mut self, kept: super::Kept) {
        self.full = kept.full;
        self.fill = kept.fill;
        self.played = kept.played;
    }

    fn tell(&mut self, line: Status) {
        self.told = Some(line.text);
    }
}

/// [`Broken`] in the file browser's viewer, keeping `kept` (08 §4a).
pub fn embed_broken(title: String, why: String, kept: super::Kept) -> super::Embedded {
    let mut window = Broken::new(title, why);
    super::Window::keep(&mut window, kept);
    super::Embedded {
        window: Box::new(window),
        settle: Box::new(|_| Some(Outcome::default())),
    }
}

/// The image window inside another window (the file browser): the window [`open`] shows,
/// without the receipt hooks. `notices` are shown whole in its rows, as `open` shows them.
pub fn embed(file: ImageFile, doc: Doc, notices: Vec<String>) -> super::Embedded {
    let window = ImageWindow::new(file, doc, Selection::default(), DEFAULT_BLOCK, notices);
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    super::Embedded {
        window: Box::new(window),
        settle: Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait)),
    }
}

/// The image window as a preview in the file browser (02 §4.2): told it is one before its first
/// pass, showing `shown` ([`fitted`], made where the preview was prepared) when the image is
/// larger. Its hand-over is [`super::Window::set_preview`] `false`.
pub fn embed_preview(
    file: ImageFile,
    doc: Doc,
    shown: Option<image::RgbaImage>,
) -> super::Embedded {
    let window = ImageWindow::previewing(file, doc, shown);
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    super::Embedded {
        window: Box::new(window),
        settle: Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait)),
    }
}

/// A save the window left running when it went away, as [`open`] waits for it: with `wait`
/// waited for, else taken only once it has finished; printed and counted either way. Then the
/// end of its journal Discard left running ([`super::JournalEnd`]). The window's outcome once
/// neither runs.
fn settle(
    leftover: &Mutex<Option<Job>>,
    journal_end: &super::JournalEnd,
    outcome: &Mutex<Outcome>,
    wait: bool,
) -> Option<Outcome> {
    let mut slot = leftover.lock().unwrap();
    if let Some(job) = slot.as_ref() {
        let stopped = || Err(anyhow!("the save stopped without a result"));
        let result = if wait {
            eprintln!("sopen: the window closed during a save; waiting for it to finish");
            job.rx.recv().unwrap_or_else(|_| stopped())
        } else {
            match job.rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => stopped(),
            }
        };
        *slot = None;
        let _ = report(&result, &mut outcome.lock().unwrap());
    }
    if !journal_end.settle(wait) {
        return None;
    }
    Some(outcome.lock().unwrap().clone())
}

// ---------------------------------------------------------------------------------------------
// Through a stream (06 §7.3): the window before the image is whole.

/// How much of the file a whole read asks for at a time: progress and Esc are this fine.
const READ_STEP: usize = 256 << 10;
/// Where a picture of the bytes so far is made: at about these shares of the file, in percent.
const PREVIEW_MARKS: [u64; 3] = [25, 50, 75];
/// How often a read looks again at a stream that failed (the stream itself reconnects at most
/// once a second, 06 §5).
const RETRY_LOOK: Duration = Duration::from_millis(100);
/// The window before the image's size is known.
const LOADING_SIZE: [f32; 2] = [960.0, 700.0];
/// What a preview says where the window would ask (02 §4.3: the info card's line too).
pub const OVER_PREVIEW: &str = "over the preview limit: Enter opens it";

/// Tests: the files whose loader ended stopped (Esc, a preview left), by their title.
#[cfg(test)]
static LOADERS_STOPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[cfg(test)]
fn note_loader_ended(title: &str, done: &Result<Loaded>) {
    if done.as_ref().is_err_and(|e| e.is::<Stopped>()) {
        LOADERS_STOPPED
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(title.to_string());
    }
}

/// Tests: the loader of a window on `title` (`host:/abs`) has ended, stopped — its reader let
/// go, so its stream sends nothing more for it.
#[cfg(test)]
pub(crate) fn loader_stopped(title: &str) -> bool {
    let stopped = LOADERS_STOPPED.lock().unwrap_or_else(|p| p.into_inner());
    stopped.iter().any(|t| t == title)
}

/// What the loading window reads.
enum Input {
    /// A remote file, through its stream.
    Stream(Source),
    /// A file already in memory (a local one) whose decode must be asked about first.
    Bytes(Vec<u8>),
}

/// The image, whole: what the image window is made of.
struct Loaded {
    doc: Doc,
    bytes: Vec<u8>,
    /// SHA-256 of the bytes read through the stream (01 §5's baseline).
    sha256: Option<[u8; 32]>,
    /// The picture a preview shows ([`fitted`]), when the window was one as the decode ended.
    shown: Option<image::RgbaImage>,
}

/// The loader was stopped (Esc, or the window closing): not a failure to report.
#[derive(Debug)]
struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Stopped {}

/// A decode that must be asked about first ([`open`] on a local file: the window asks).
#[derive(Debug)]
struct Asks;

impl std::fmt::Display for Asks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("decoding this image needs more memory than sopen takes without asking")
    }
}

impl std::error::Error for Asks {}

/// Which picture of an image still loading is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sketch {
    /// The Exif thumbnail.
    Thumb,
    /// A decode of the first `at` bytes.
    Partial { at: u64 },
}

/// What the loader has found so far: what the loading window shows.
#[derive(Default)]
struct Progress {
    /// The header read ended (with a header or without).
    probed: bool,
    header: Option<probe::Header>,
    /// The memory line is up: the loader waits for Continue.
    ask: Option<probe::Ask>,
    /// A preview over its pixel budget (02 §4.3) waits for the hand-over: what it says.
    held: Option<String>,
    /// The largest decode Continue was given for.
    allowed: u64,
    /// Bytes of the file read so far.
    loaded: u64,
    /// The picture to show, newest last made.
    sketch: Option<(Sketch, Arc<image::RgbaImage>)>,
    /// Pictures of the bytes so far made up to now.
    partials: usize,
    /// One is being made: a mark reached meanwhile is skipped.
    previewing: bool,
    /// The stream failed, and the read waits for it to come back: its words.
    warning: Option<String>,
    decoding: bool,
    done: Option<Result<Loaded>>,
    /// The loader has ended (its result is in `done`, or was taken).
    ended: bool,
    /// What a loader stopped in a preview had read, for the one that reads on ([`Load::again`]);
    /// freed with the window when its display changes.
    kept: Option<ReadSoFar>,
    /// Tests: the largest buffer asked of the allocator for this image (its bytes, a decode).
    #[cfg(test)]
    reserved: u64,
    /// Tests: the buffer the file is read into, while anything holds it.
    #[cfg(test)]
    buffer: std::sync::Weak<RwLock<Vec<u8>>>,
}

/// What the loading window and its workers share.
struct Load {
    /// Up to this much memory nothing is asked.
    budget: u64,
    cancel: AtomicBool,
    progress: Mutex<Progress>,
    /// Continue, a stop, a picture made.
    moved: Condvar,
    /// The window to repaint, once it has drawn.
    ctx: Mutex<Option<egui::Context>>,
    /// The window is a preview: its picture is fitted where it is decoded.
    preview: AtomicBool,
    /// The preview's pixel budget (02 §4.3): while the window is a preview, a picture of more
    /// pixels is not read past its header ([`Load::hold`]). `u64::MAX`: none.
    pixels: u64,
    /// A window shows the wait for a stream that failed, and Esc ends it. Without one
    /// (`SOPEN_AUTOSAVE`) nobody could: the failure ends the run.
    waits: bool,
    /// The stopped loader this one reads on from ([`Load::again`]), until its read is taken.
    before: Mutex<Option<Arc<Load>>>,
    /// Tests: a picture of the bytes so far waits here before it is made.
    #[cfg(test)]
    hold_sketch: AtomicBool,
    /// Tests: the loader panics as it starts (a loader that never says it ended, but for its
    /// guard).
    #[cfg(test)]
    panics: AtomicBool,
    /// Tests: the loader's thread waits here once its loader has returned, before it says it
    /// ended (a successor waiting on it meanwhile).
    #[cfg(test)]
    linger: AtomicBool,
    /// Tests: 1, the read's last step waits before it counts (2 while it waits) until a stop's
    /// look has been taken ([`Streaming::stop_reading`] lets it go); 3, it waits on past that look
    /// until the test sets 0.
    #[cfg(test)]
    last_step: std::sync::atomic::AtomicU8,
    /// Tests: 1, the loader waits once its read is whole, before the stop and the decode are
    /// decided (2 while it waits), until the test sets 0.
    #[cfg(test)]
    decision: std::sync::atomic::AtomicU8,
}

impl Load {
    fn new(budget: u64) -> Arc<Self> {
        Arc::new(Self::made(budget, true))
    }

    /// For a run without a window: nothing is asked, and a failed stream is not waited for.
    fn windowless() -> Arc<Self> {
        Arc::new(Self::made(u64::MAX, false))
    }

    /// A preview's (02 §4.2): told it is one before the loader runs, a picture over `pixels`
    /// held at its header (`None`: the budget was lifted).
    fn previewing(budget: u64, pixels: Option<u64>) -> Arc<Self> {
        Arc::new(Self {
            preview: AtomicBool::new(true),
            pixels: pixels.unwrap_or(u64::MAX),
            ..Self::made(budget, true)
        })
    }

    /// A loader to read on where `before` was stopped (its preview's bar came back, M40): the
    /// same budgets, told the same of being a preview, the header, the picture and how far it
    /// read — on screen until it makes a newer one — and, once that one has ended, what it read
    /// ([`Load::carried`]).
    fn again(before: &Arc<Load>) -> Arc<Self> {
        let load = Self {
            preview: AtomicBool::new(before.preview.load(Ordering::SeqCst)),
            pixels: before.pixels,
            before: Mutex::new(Some(before.clone())),
            #[cfg(test)]
            hold_sketch: AtomicBool::new(before.hold_sketch.load(Ordering::SeqCst)),
            ..Self::made(before.budget, before.waits)
        };
        {
            let (was, mut now) = (before.progress(), load.progress());
            now.probed = was.probed;
            now.header = was.header.clone();
            now.sketch = was.sketch.clone();
            now.allowed = was.allowed;
            now.loaded = was.loaded;
        }
        Arc::new(load)
    }

    /// What the stopped loader this one reads on from had read, once it has ended — its stop
    /// wakes it at once — taken from it; one that ended with nothing kept hands on the one it
    /// was itself waiting for. `None`: this one starts afresh (it was stopped before the file's
    /// body, or none came before). Stopped meanwhile, this one keeps what it took, or the one it
    /// waits for, for the loader after it — at its own stop, not when that one ends.
    fn carried(&self) -> Result<Option<ReadSoFar>> {
        let mut before = self.before.lock().unwrap_or_else(|p| p.into_inner()).take();
        while let Some(was) = before {
            let mut progress = was.progress();
            while !progress.ended {
                if self.cancel.load(Ordering::SeqCst) {
                    drop(progress);
                    *self.before.lock().unwrap_or_else(|p| p.into_inner()) = Some(was);
                    bail!(Stopped);
                }
                progress = was
                    .moved
                    .wait_timeout(progress, RETRY_LOOK)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            }
            let kept = progress.kept.take();
            drop(progress);
            match kept {
                Some(kept) if self.stopped().is_err() => {
                    self.progress().kept = Some(kept);
                    bail!(Stopped);
                }
                Some(kept) => return Ok(Some(kept)),
                None => before = was.before.lock().unwrap_or_else(|p| p.into_inner()).take(),
            }
        }
        self.stopped()?;
        Ok(None)
    }

    fn made(budget: u64, waits: bool) -> Self {
        Self {
            budget,
            waits,
            cancel: AtomicBool::new(false),
            progress: Mutex::default(),
            moved: Condvar::new(),
            ctx: Mutex::default(),
            preview: AtomicBool::new(false),
            pixels: u64::MAX,
            before: Mutex::default(),
            #[cfg(test)]
            hold_sketch: AtomicBool::new(false),
            #[cfg(test)]
            panics: AtomicBool::new(false),
            #[cfg(test)]
            linger: AtomicBool::new(false),
            #[cfg(test)]
            last_step: std::sync::atomic::AtomicU8::new(0),
            #[cfg(test)]
            decision: std::sync::atomic::AtomicU8::new(0),
        }
    }

    fn progress(&self) -> std::sync::MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The window shows something new.
    fn wake(&self) {
        let ctx = self.ctx.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    }

    fn stopped(&self) -> Result<()> {
        if self.cancel.load(Ordering::SeqCst) {
            bail!(Stopped);
        }
        Ok(())
    }

    /// Shows the memory line and waits for Continue (06 §7.3): until then nothing more is
    /// fetched and nothing is reserved. A decode no larger than one already continued is not
    /// asked about again.
    fn ask(&self, ask: probe::Ask) -> Result<()> {
        let mut progress = self.progress();
        if matches!(ask, probe::Ask::Decode { need, .. } if need <= progress.allowed) {
            return Ok(());
        }
        progress.ask = Some(ask);
        self.wake();
        while progress.ask.is_some() && !self.cancel.load(Ordering::SeqCst) {
            progress = self
                .moved
                .wait_timeout(progress, RETRY_LOOK)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        drop(progress);
        self.stopped()
    }

    /// 02 §4.3 in a preview: a picture of `w`×`h` over the preview's pixel budget reads nothing
    /// past its header (or, where no header was found, is not decoded) while the window is a
    /// preview — it says so — and goes on once it is a viewer.
    fn hold(&self, (w, h): (u32, u32)) -> Result<()> {
        if u64::from(w) * u64::from(h) <= self.pixels {
            return Ok(());
        }
        let mut progress = self.progress();
        while self.preview.load(Ordering::SeqCst) && !self.cancel.load(Ordering::SeqCst) {
            if progress.held.is_none() {
                progress.held = Some(format!("image is {w}×{h}; Enter opens it"));
                self.wake();
            }
            progress = self
                .moved
                .wait_timeout(progress, RETRY_LOOK)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        progress.held = None;
        drop(progress);
        self.stopped()
    }

    /// Continue: the loader goes on.
    fn go(&self) {
        let mut progress = self.progress();
        if let Some(probe::Ask::Decode { need, .. } | probe::Ask::Both { need, .. }) =
            progress.ask.take()
        {
            progress.allowed = progress.allowed.max(need);
        }
        drop(progress);
        self.moved.notify_all();
    }

    /// Whether a decode of `need` bytes goes on without asking: within the budget, or continued.
    fn within(&self, need: u64) -> bool {
        need <= self.budget || need <= self.progress().allowed
    }

    fn warn(&self, warning: Option<String>) {
        let mut progress = self.progress();
        if progress.warning != warning {
            progress.warning = warning;
            drop(progress);
            self.wake();
        }
    }

    #[cfg(test)]
    fn note_reserved(&self, bytes: u64) {
        let mut progress = self.progress();
        progress.reserved = progress.reserved.max(bytes);
    }
}

/// `buf.len()` bytes at `off` through the stream (fewer at the end of the file). A stream that
/// failed is waited for, its words shown meanwhile (06 §5); a stop ends the wait.
fn read_through(reader: &mut Reader, off: u64, buf: &mut [u8], load: &Load) -> Result<usize> {
    loop {
        match reader.read_at(off, buf, &load.cancel) {
            Ok(n) => {
                load.warn(None);
                return Ok(n);
            }
            Err(ReadError::Cancelled) => bail!(Stopped),
            Err(ReadError::Failed(reason)) if load.waits => {
                load.warn(Some(reason));
                std::thread::sleep(RETRY_LOOK);
                load.stopped()?;
            }
            Err(e) => return Err(anyhow!(e)),
        }
    }
}

/// The loader: the header, the memory line where one is due, the whole file with pictures of
/// it on the way, the decode. Runs on a worker; `Err(Stopped)` when it was stopped.
fn load_input(input: Input, load: &Arc<Load>) -> Result<Loaded> {
    #[cfg(test)]
    if load.panics.load(Ordering::SeqCst) {
        panic!("a loader that panics (a test's)");
    }
    let source = match input {
        Input::Bytes(bytes) => {
            // The size and the thumbnail, as a stream's window has them while it asks.
            if let Ok(probe::Probe::Header(header)) = probe::probe(&mut probe::Head::of(&bytes)) {
                let mut progress = load.progress();
                progress.sketch = header
                    .thumb
                    .clone()
                    .map(|thumb| (Sketch::Thumb, Arc::new(thumb)));
                progress.header = Some(header);
            }
            {
                let mut progress = load.progress();
                progress.probed = true;
                progress.loaded = bytes.len() as u64;
            }
            return decode_loaded(bytes, None, load);
        }
        Input::Stream(source) => source,
    };
    let size = source.size();
    // A loader reading on where a stopped one was (M40) goes on from what that one read — its
    // buffer, reader, hash and marks — so no range of the file crosses twice.
    let ReadSoFar {
        header,
        bytes,
        mut reader,
        mut hasher,
        mut mark,
    } = match load.carried()? {
        Some(kept) => kept,
        None => begin(&source, size, load)?,
    };
    #[cfg(test)]
    {
        load.progress().buffer = Arc::downgrade(&bytes);
    }
    let mut step = vec![0u8; READ_STEP];
    let mut at = bytes.read().unwrap_or_else(|p| p.into_inner()).len() as u64;
    // What it has counts from the moment it has it: the stopped loader's last step may have
    // landed after this one copied its count ([`Load::again`]), and a stop's look goes by it.
    load.progress().loaded = at;
    while at < size {
        let want = READ_STEP.min((size - at) as usize);
        let n = match read_through(&mut reader, at, &mut step[..want], load) {
            Ok(n) => n,
            // Stopped in a preview (its bar left): what it read is kept for the loader that
            // reads on, until the window goes.
            Err(e) if e.is::<Stopped>() && load.preview.load(Ordering::SeqCst) => {
                keep_read(
                    load,
                    ReadSoFar {
                        header,
                        bytes,
                        reader,
                        hasher,
                        mark,
                    },
                    size,
                );
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        if n == 0 {
            bail!("the file ended after {at} of its {size} bytes");
        }
        hasher.update(&step[..n]);
        bytes
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .extend_from_slice(&step[..n]);
        at += n as u64;
        #[cfg(test)]
        if at == size
            && load
                .last_step
                .compare_exchange(1, 2, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            while load.last_step.load(Ordering::SeqCst) >= 2 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        load.progress().loaded = at;
        load.wake();
        let mut reached = false;
        while mark < PREVIEW_MARKS.len() && at < size && at * 100 >= size * PREVIEW_MARKS[mark] {
            mark += 1;
            reached = true;
        }
        if let Some(header) = header.as_ref().filter(|h| reached && h.has_partials()) {
            sketch(header, at, &bytes, load);
        }
    }
    #[cfg(test)]
    if load
        .decision
        .compare_exchange(1, 2, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        while load.decision.load(Ordering::SeqCst) == 2 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    // A picture still being made reads the bytes: it ends first.
    let mut progress = load.progress();
    while progress.previewing {
        progress = load.moved.wait(progress).unwrap_or_else(|p| p.into_inner());
    }
    // Every byte is in. A stop and the decode are decided under the lock a preview's host looks
    // at the read and stops it under ([`Streaming::stop_reading`]): a stop whose look came first
    // — the read still under way an instant before it ended — keeps the bytes for the loader that
    // reads on; after this, the host sees every byte in and stops nothing.
    if load.cancel.load(Ordering::SeqCst) {
        drop(progress);
        if load.preview.load(Ordering::SeqCst) {
            keep_read(
                load,
                ReadSoFar {
                    header,
                    bytes,
                    reader,
                    hasher,
                    mark,
                },
                size,
            );
        }
        bail!(Stopped);
    }
    drop(progress);
    drop(reader);
    drop(source);
    let bytes = std::mem::take(&mut *bytes.write().unwrap_or_else(|p| p.into_inner()));
    decode_loaded(bytes, Some(hasher.finalize().into()), load)
}

/// Keeps what a loader stopped in a preview read of its `size`-byte file, for the loader that
/// reads on (M40) — freed with the window when its display changes. A mark counts as passed only
/// up to the picture that landed: one a stop cut short (or a mark skipped while a picture was
/// being made) is made again at the next step of the read.
fn keep_read(load: &Load, mut read: ReadSoFar, size: u64) {
    let mut progress = load.progress();
    let landed = match &progress.sketch {
        Some((Sketch::Partial { at }, _)) => *at,
        _ => 0,
    };
    let marks = PREVIEW_MARKS.iter().take(read.mark);
    read.mark = marks.filter(|m| landed * 100 >= size * **m).count();
    progress.kept = Some(read);
}

/// What a stream's loader has read so far, and how it goes on: what a loader stopped in a
/// preview keeps for the one that reads on (M40).
struct ReadSoFar {
    header: Option<probe::Header>,
    /// The file's first bytes, in the buffer reserved for all of it.
    bytes: Arc<RwLock<Vec<u8>>>,
    /// Its reader, kept open: eviction spares its window (06 §3), so what was fetched ahead of
    /// it — and what was on its way at the stop — is still in the stream's cache.
    reader: Reader,
    hasher: Sha256,
    /// The marks of [`PREVIEW_MARKS`] passed: none is made again.
    mark: usize,
}

/// A stream's loader from its start: the header — its size and thumbnail on screen, a
/// preview's budget, the memory line — then the buffer for the whole file, reserved.
fn begin(source: &Source, size: u64, load: &Arc<Load>) -> Result<ReadSoFar> {
    let found = {
        let mut head = probe::Head::new(size, probe::HEADER_CAP, |off, buf| {
            // A reader of its own for each block: one at no position reads nothing ahead of
            // what it is asked for (06 §4), so the header costs its own blocks and no more.
            let mut reader = source.reader(ReaderKind::Bulk);
            read_through(&mut reader, off, buf, load).map_err(|e| {
                if e.is::<Stopped>() {
                    std::io::Error::other(Stopped)
                } else {
                    std::io::Error::other(format!("{e:#}"))
                }
            })
        });
        probe::probe(&mut head)
    };
    load.stopped()?;
    let header = match found.map_err(|e| anyhow!("{e}"))? {
        probe::Probe::Header(header) => Some(header),
        probe::Probe::Unknown => None,
        probe::Probe::Refused(why) => bail!(why),
    };
    {
        let mut progress = load.progress();
        progress.probed = true;
        // A loader reading on where one was stopped keeps the picture that one drew.
        if progress.sketch.is_none() {
            progress.sketch = header
                .as_ref()
                .and_then(|h| h.thumb.clone())
                .map(|thumb| (Sketch::Thumb, Arc::new(thumb)));
        }
        progress.header = header.clone();
    }
    load.wake();
    if let Some(header) = &header {
        load.hold((header.width, header.height))?;
    }
    // Before any pixel data: what going on will hold in memory.
    let decode = header.as_ref().map(|h| (h.need, h.upright()));
    if let Some(ask) = probe::ask_open(size, decode, load.budget) {
        load.ask(ask)?;
    }
    let len = usize::try_from(size).context("the file is larger than this machine can address")?;
    let bytes = Arc::new(RwLock::new(Vec::<u8>::new()));
    {
        let mut buf = bytes.write().unwrap_or_else(|p| p.into_inner());
        #[cfg(test)]
        load.note_reserved(size);
        buf.try_reserve_exact(len).map_err(|_| {
            anyhow!(
                "not enough memory: the system refused {} for this file",
                probe::memory_text(size)
            )
        })?;
    }
    Ok(ReadSoFar {
        header,
        bytes,
        reader: source.reader(ReaderKind::Bulk),
        hasher: Sha256::new(),
        mark: 0,
    })
}

/// Starts the loader of `input` on a worker of its own, its result handed to `load`; `title`
/// names its file (tests: [`loader_stopped`]).
fn start_loader(input: Input, load: &Arc<Load>, title: String) -> Result<()> {
    let worker = load.clone();
    #[cfg(not(test))]
    let _ = title;
    /// Says the loader ended however it ends — a panic too — so a loader waiting on it
    /// ([`Load::carried`]) is never left waiting.
    struct Ended(Arc<Load>);
    impl Drop for Ended {
        fn drop(&mut self) {
            self.0.progress().ended = true;
            self.0.moved.notify_all();
            self.0.wake();
        }
    }
    std::thread::Builder::new()
        .name("image-load".into())
        .spawn(move || {
            let ended = Ended(worker.clone());
            let done = load_input(input, &worker);
            #[cfg(test)]
            note_loader_ended(&title, &done);
            #[cfg(test)]
            while worker.linger.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            worker.progress().done = Some(done);
            drop(ended);
        })
        .context("cannot start reading the image")?;
    Ok(())
}

/// The first `end` bytes of a file still arriving, as a decoder reads them: each read looks at
/// the buffer only for as long as it copies from it, so the read of the file goes on while a
/// picture of its first part is decoded (06 §7.3: a mark reached meanwhile is skipped — the
/// read does not wait).
struct Arrived {
    bytes: Arc<RwLock<Vec<u8>>>,
    end: u64,
    pos: u64,
}

impl std::io::Read for Arrived {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let bytes = self.bytes.read().unwrap_or_else(|p| p.into_inner());
        let end = (self.end as usize).min(bytes.len());
        let at = (self.pos as usize).min(end);
        let n = buf.len().min(end - at);
        buf[..n].copy_from_slice(&bytes[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl std::io::Seek for Arrived {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let next = match to {
            std::io::SeekFrom::Start(at) => Some(at),
            std::io::SeekFrom::End(by) => self.end.checked_add_signed(by),
            std::io::SeekFrom::Current(by) => self.pos.checked_add_signed(by),
        };
        self.pos = next.ok_or_else(|| std::io::Error::other("a seek before the start"))?;
        Ok(self.pos)
    }
}

/// Starts a picture of the first `at` bytes on a worker of its own, unless one is being made
/// (the mark is skipped) or the decode it needs was not continued.
fn sketch(header: &probe::Header, at: u64, bytes: &Arc<RwLock<Vec<u8>>>, load: &Arc<Load>) {
    if !load.within(header.need) {
        return;
    }
    {
        let mut progress = load.progress();
        if progress.previewing {
            return;
        }
        progress.previewing = true;
    }
    /// Whatever happens to the decode, the loader is not left waiting for it.
    struct Ends(Arc<Load>);
    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.progress().previewing = false;
            self.0.moved.notify_all();
            self.0.wake();
        }
    }
    let (header, bytes, load) = (header.clone(), bytes.clone(), load.clone());
    let ends = Ends(load.clone());
    let made = std::thread::Builder::new()
        .name("image-partial".into())
        .spawn(move || {
            let _ends = ends;
            #[cfg(test)]
            while load.hold_sketch.load(Ordering::SeqCst) && load.stopped().is_ok() {
                std::thread::sleep(Duration::from_millis(1));
            }
            // Stopped (Esc, the window closing): no picture is started, and none is shown.
            if load.stopped().is_err() {
                return;
            }
            let prefix = Arrived {
                bytes,
                end: at,
                pos: 0,
            };
            let picture = probe::partial(prefix, &header, PREVIEW_SIDE);
            #[cfg(test)]
            load.note_reserved(probe::largest_reserved());
            if let Some(picture) = picture.filter(|_| load.stopped().is_ok()) {
                let mut progress = load.progress();
                progress.sketch = Some((Sketch::Partial { at }, Arc::new(picture)));
                progress.partials += 1;
            }
        });
    // No thread to make it on: no picture this time (the guard went with the closure).
    drop(made);
}

/// The decode of the whole file, asked about first where the header could not be (06 §7.3).
fn decode_loaded(bytes: Vec<u8>, sha256: Option<[u8; 32]>, load: &Arc<Load>) -> Result<Loaded> {
    load.progress().decoding = true;
    load.wake();
    let doc = Doc::decode_asking(&bytes, &|| load.stopped(), &|need, size| {
        // A header the walk did not find (06 §7.3): the preview's budget looked at here.
        load.hold(size)?;
        match probe::ask_decode(need, size, load.budget) {
            Some(ask) => load.ask(ask),
            None => Ok(()),
        }
    });
    #[cfg(test)]
    load.note_reserved(probe::largest_reserved());
    let doc = doc?;
    let shown = load
        .preview
        .load(Ordering::SeqCst)
        .then(|| fitted(&doc))
        .flatten();
    load.progress().decoding = false;
    Ok(Loaded {
        doc,
        bytes,
        sha256,
        shown,
    })
}

/// Where an image window gives way to the hex window (06 §7.3): Hex view on the memory line, or
/// a file that does not decode. The window leaves the hex window's file here — a remote one on
/// the same stream, nothing read again; a local one read in place — and whoever hosts it (the
/// file browser, or [`open_stream`]'s own window) shows the hex window in its place after that
/// pass.
#[derive(Clone)]
pub struct HexSwitch {
    /// What the stream was opened to wake ([`super::hex::Repaint::waker`]): the hex window binds
    /// its context to it.
    repaint: super::hex::Repaint,
    /// A local file's path: its hex window reads it in place.
    local: Option<PathBuf>,
    wanted: Arc<Mutex<Option<GivenWay>>>,
    /// Tests: run where the local file is opened, just before it is (a barrier).
    #[cfg(test)]
    before_open: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// What an image window that gave way leaves its host: the hex window's file, the notices its
/// rows open with, and whether it gave way because the file does not decode (else: Hex view was
/// asked for).
type GivenWay = (super::hex::HexFile, Vec<String>, bool);

impl HexSwitch {
    /// For a stream opened to wake `repaint`.
    pub fn new(repaint: super::hex::Repaint) -> Self {
        Self {
            repaint,
            local: None,
            wanted: Arc::default(),
            #[cfg(test)]
            before_open: None,
        }
    }

    /// For a local file at `path`, which the hex window reads in place.
    pub fn local(path: PathBuf) -> Self {
        Self {
            repaint: Default::default(),
            local: Some(path),
            wanted: Arc::default(),
            #[cfg(test)]
            before_open: None,
        }
    }

    /// The hex window's file and its first rows' notices (why the image did not decode), once
    /// the image window has given way; taken once.
    pub fn take(&self) -> Option<GivenWay> {
        self.wanted.lock().unwrap_or_else(|p| p.into_inner()).take()
    }
}

/// What the loading window's last pass drew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drawn {
    Nothing,
    /// The size line alone.
    Lines,
    Sketch(Sketch),
}

/// The image window on a file it does not have yet (06 §7.3): the header's size and the Exif
/// thumbnail first, the memory line where the decode is large, then the file streaming in with
/// pictures of what has arrived, and — once it is whole — the image window itself.
struct Streaming {
    title: String,
    /// What the image window is made of once the image is whole.
    parts: Option<(Origin, PathBuf, Vec<String>)>,
    /// The stream, until the image is whole.
    source: Option<Source>,
    size: u64,
    load: Arc<Load>,
    hooks: Hooks,
    /// A window of its own ([`open_stream`]): what Save will not keep is said on the terminal
    /// too, and the window takes the image's size once it is known.
    standalone: bool,
    /// A view of the file browser's viewer (08 §8): the memory line names Hex view's key 2.
    in_viewer: bool,
    image: Option<Box<ImageWindow>>,
    outcome: Arc<Mutex<Outcome>>,
    leftover: Arc<Mutex<Option<Job>>>,
    journal_end: super::JournalEnd,
    /// Why the file cannot be shown after all ([`super::Window::failure`]).
    failed: Arc<Mutex<Option<String>>>,
    tex: Option<(Sketch, TextureHandle)>,
    /// Whose textures `tex` is among ([`textures_of`]).
    tex_in: usize,
    preview: bool,
    /// A file at a revision ([`super::Window::set_read_only`]): the image window, once made,
    /// is told so before its first pass.
    read_only: bool,
    drawn: Drawn,
    /// The memory line was on screen in the last pass.
    asked: bool,
    /// `first` went to the stats line (06 §11).
    first: bool,
    /// The window was given the image's size.
    sized: bool,
    /// This machine's physical memory, for the memory line.
    physical: Option<u64>,
    /// `SOPEN_KEYS`, for the image window once the image is whole (a window of its own only).
    script: std::collections::VecDeque<super::browser::Play>,
    /// Where the window gives way to the hex window (a stream's, or a local file's).
    switch: Option<HexSwitch>,
    /// A local file's hex window being opened off the frame (Hex view, a file that does not
    /// decode): the window says so until it is there.
    hex_opening: Option<HexOpening>,
    /// ← or → taken while it loads ([`super::Window::take_step`]).
    step: Option<i8>,
    /// The view the folder's image before this one had (08 §4a), for the image window it
    /// becomes; told only to an image a folder step opened ([`super::Window::keep`]).
    kept: super::Kept,
    /// `R` / `L` taken while it loads, in quarters clockwise (VW-orient).
    turns: u8,
    /// A folder step opened it: a file that does not decode says so in place and the arrows
    /// move on ([`Broken`]), rather than giving way to the hex window, where they move a cursor.
    stepped: bool,
    /// That file, said in place.
    broken: Option<Broken>,
    /// What its host told it while it loads ([`super::Window::tell`]), on its status row.
    told: Option<Status>,
}

/// A local file opened for the hex window on a thread of its own — a disk (a network mount
/// that stalls) is never waited on by a frame — then given to `switch` with `notices`.
struct HexOpening {
    switch: HexSwitch,
    notices: Vec<String>,
    /// The file does not decode ([`GivenWay`]'s flag).
    failed: bool,
    opened: Receiver<std::result::Result<super::hex::HexFile, String>>,
}

impl Drop for Streaming {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Streaming {
    fn new(
        input: Input,
        origin: Origin,
        cache_root: &Path,
        hooks: &Hooks,
        notices: Vec<String>,
        budget: u64,
    ) -> Result<Self> {
        Self::on(input, origin, cache_root, hooks, notices, Load::new(budget))
    }

    /// [`Streaming::new`] with its loader's `load` (a preview's: [`Load::previewing`]).
    fn on(
        input: Input,
        origin: Origin,
        cache_root: &Path,
        hooks: &Hooks,
        notices: Vec<String>,
        load: Arc<Load>,
    ) -> Result<Self> {
        let (source, size) = match &input {
            Input::Stream(source) => (Some(source.clone()), source.size()),
            Input::Bytes(bytes) => (None, bytes.len() as u64),
        };
        let preview = load.preview.load(Ordering::SeqCst);
        start_loader(input, &load, origin.display())?;
        Ok(Self {
            title: origin.display(),
            parts: Some((origin, cache_root.to_path_buf(), notices)),
            source,
            size,
            load,
            hooks: hooks.clone(),
            standalone: false,
            in_viewer: false,
            image: None,
            outcome: Arc::default(),
            leftover: Arc::default(),
            journal_end: super::JournalEnd::default(),
            failed: Arc::default(),
            tex: None,
            tex_in: 0,
            preview,
            read_only: false,
            drawn: Drawn::Nothing,
            asked: false,
            first: false,
            sized: false,
            physical: probe::physical_memory(),
            script: Default::default(),
            switch: None,
            hex_opening: None,
            step: None,
            kept: super::Kept::default(),
            turns: 0,
            stepped: false,
            broken: None,
            told: None,
        })
    }

    /// The window gives way to the hex window through `switch` (06 §7.3) — a stream's only: the
    /// stream is what the hex window reads.
    fn switching(mut self, switch: Option<HexSwitch>) -> Self {
        self.switch = switch.filter(|s| self.source.is_some() || s.local.is_some());
        self
    }

    /// Stops the loader: nothing more is asked of the stream, and nothing read is kept.
    fn stop(&self) {
        self.load.cancel.store(true, Ordering::SeqCst);
        self.load.moved.notify_all();
        if let Some(source) = &self.source {
            source.interrupt();
        }
    }

    fn fail(&mut self, ctx: &egui::Context, why: String) {
        *self.failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(why);
        self.source = None;
        // A preview's failure is its host's to show (the info card, 02 §4.2): it never closes
        // the window it is drawn in (M40-esc: a window of its own become one).
        if !self.preview {
            super::request_close(ctx);
        }
    }

    /// Gives way to the hex window (06 §7.3): Hex view (`why` `None`), or a file that does not
    /// decode (`why`, said first in the hex window's rows). The loader stops and keeps nothing;
    /// the stream is the hex window's, with what it has read. Without a stream there is no hex
    /// window to give way to, and a failure is said as before — as it is when the stream itself
    /// is not live (it changed, failed or closed): that is what failed, not the file's content.
    fn give_way(&mut self, ctx: &egui::Context, why: Option<String>) {
        let live = self
            .source
            .as_ref()
            .is_some_and(|s| s.state().status().is_none());
        let switch = self.switch.take().filter(|s| match &self.source {
            Some(_) => live || why.is_none(),
            None => s.local.is_some(),
        });
        let Some(switch) = switch else {
            if let Some(why) = why {
                self.fail(ctx, why);
            }
            return;
        };
        // The loader stops (a read it waits on is woken); the stream goes on, as the hex
        // window's.
        self.stop();
        let Some((origin, cache_root, mut notices)) = self.parts.take() else {
            return;
        };
        let failed = why.is_some();
        if let Some(why) = why {
            notices.insert(0, format!("{why}; the file is shown as bytes"));
        }
        let file = match (self.source.take(), &switch.local) {
            (Some(source), _) => {
                super::hex::HexFile::streamed(origin, source, switch.repaint.clone(), &cache_root)
            }
            (None, Some(path)) => {
                let path = path.clone();
                return self.open_hex(ctx, switch, (path, origin, cache_root), notices, failed);
            }
            (None, None) => return,
        };
        *switch.wanted.lock().unwrap_or_else(|p| p.into_inner()) = Some((file, notices, failed));
        ctx.request_repaint();
    }

    /// Opens the local file at `path` (`origin`'s, with sopen's cache at `cache_root`) for the
    /// hex window on a thread of its own ([`HexOpening`]); the window is woken when it is open,
    /// or could not be.
    fn open_hex(
        &mut self,
        ctx: &egui::Context,
        switch: HexSwitch,
        (path, origin, cache_root): (PathBuf, Origin, PathBuf),
        notices: Vec<String>,
        failed: bool,
    ) {
        let (tx, opened) = mpsc::channel();
        let (woken, wake) = (ctx.clone(), ctx.clone());
        #[cfg(test)]
        let pause = switch.before_open.clone();
        let spawned = std::thread::Builder::new()
            .name("hex-open".into())
            .spawn(move || {
                #[cfg(test)]
                if let Some(pause) = pause {
                    pause();
                }
                let made = super::hex::Base::open_as(&path, &origin.display())
                    .map(|base| super::hex::HexFile::new(origin, base, None, &cache_root))
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(made);
                woken.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.hex_opening = Some(HexOpening {
                    switch,
                    notices,
                    failed,
                    opened,
                });
                wake.request_repaint();
            }
            Err(e) => self.fail(ctx, format!("cannot open the hex view: {e}")),
        }
    }

    /// The local file's hex window, once its thread has opened it: given to the host — or why
    /// it could not be, as the window's failure.
    fn hex_opened(&mut self, ctx: &egui::Context) {
        let Some(opening) = &self.hex_opening else {
            return;
        };
        let made = match opening.opened.try_recv() {
            Ok(made) => made,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("cannot open the hex view: its thread ended".to_string())
            }
        };
        let HexOpening {
            switch,
            notices,
            failed,
            ..
        } = self.hex_opening.take().expect("looked at above");
        match made {
            Ok(file) => {
                *switch.wanted.lock().unwrap_or_else(|p| p.into_inner()) =
                    Some((file, notices, failed));
                ctx.request_repaint();
            }
            Err(why) => self.fail(ctx, why),
        }
    }

    /// The loader's result, once it has one: the image window, or why there is none.
    fn finish(&mut self, ctx: &egui::Context) {
        let Some(done) = self.load.progress().done.take() else {
            return;
        };
        if let Some(source) = &self.source {
            if !self.first {
                source.mark(Mark::First);
                self.first = true;
            }
        }
        let loaded = match done {
            Ok(loaded) => loaded,
            Err(e) if e.is::<Stopped>() => return,
            // A preview's failure is its host's to show (the info card, 02 §4.2): it neither
            // closes the window it is drawn in nor gives way to a hex window nobody shows.
            Err(e) if self.preview => {
                self.stop();
                self.source = None;
                *self.failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(format!("{e:#}"));
                return;
            }
            // Reached by ← / →: said in place, the arrows moving on (08 §4a).
            Err(e) if self.stepped => {
                self.stop();
                self.source = None;
                self.switch = None;
                let mut broken = Broken::new(self.title.clone(), format!("{e:#}"));
                super::Window::keep(&mut broken, self.kept);
                self.broken = Some(broken);
                return;
            }
            // A file that does not decode is shown as bytes, on the stream it was read through.
            Err(e) => return self.give_way(ctx, Some(format!("{e:#}"))),
        };
        self.source = None;
        self.switch = None;
        let Some((mut origin, cache_root, notices)) = self.parts.take() else {
            return;
        };
        if loaded.sha256.is_some() {
            origin.at.sha256 = loaded.sha256;
        }
        let mut file = ImageFile::new(origin, loaded.bytes, &cache_root);
        if let Some(sha) = loaded.sha256 {
            // The whole hash the journal's evidence is (07 §3 `seen`), from the streamed read.
            file = file.knowing(sha);
        }
        let (mut doc, mut sel, mut block) = (loaded.doc, Selection::default(), DEFAULT_BLOCK);
        if let Err(e) = apply_state(&mut doc, &mut sel, &mut block, &self.hooks) {
            return self.fail(ctx, format!("{e:#}"));
        }
        if self.standalone {
            if let Some(line) = doc.not_kept_line() {
                eprintln!("sopen: {line}");
            }
            if !file.can_replace() {
                eprintln!("sopen: {CANNOT_REPLACE}");
            }
        }
        let mut window = ImageWindow::new(file, doc, sel, block, notices);
        window.ask_close = self.hooks.state.ask_close;
        window.restore_first = self.hooks.state.restore;
        window.scripted = self.hooks.screenshot.is_some();
        window.script = std::mem::take(&mut self.script);
        window.outcome = self.outcome.clone();
        window.leftover = self.leftover.clone();
        window.journal_end = self.journal_end.clone();
        window.preview = self.preview;
        window.shown = loaded.shown.filter(|_| self.preview);
        super::Window::set_read_only(&mut window, self.read_only);
        // `R` / `L` pressed while it loaded (VW-orient): as if pressed now — an edit, or on
        // screen only for a read-only picture.
        if self.turns != 0 {
            window.turn(self.turns);
        }
        // The view as it is now — a folder step's, or `F` / `0` pressed while it loaded.
        super::Window::keep(&mut window, self.kept);
        self.tex = None;
        self.image = Some(Box::new(window));
    }

    /// `W×H, N MB, loading N %` (06 §7.3); the size alone while nothing is known of the picture.
    fn line(&self, progress: &Progress) -> String {
        let mut parts = Vec::new();
        if let Some(header) = &progress.header {
            let (w, h) = header.upright();
            parts.push(format!("{w}×{h}"));
        }
        parts.push(probe::size_text(self.size));
        if self.hex_opening.is_some() {
            parts.push("opening the hex view…".into());
        } else if progress.ask.is_some() || progress.held.is_some() {
            // It waits for an answer, or for the hand-over: nothing loads and nothing decodes.
        } else if progress.decoding {
            parts.push("decoding…".into());
        } else if !progress.probed {
            parts.push("loading…".into());
        } else {
            let percent = progress.loaded * 100 / self.size.max(1);
            parts.push(format!("loading {percent} %"));
        }
        parts.join(", ")
    }

    fn loading(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (line, ask, held, warning, sketch, upright) = {
            let progress = self.load.progress();
            (
                self.line(&progress),
                // Its answer is given while the hex view opens: nothing more is asked.
                progress.ask.filter(|_| self.hex_opening.is_none()),
                progress.held.clone(),
                progress.warning.clone(),
                progress.sketch.clone(),
                progress.header.as_ref().map(probe::Header::upright),
            )
        };
        let probed = self.load.progress().probed;
        if self.standalone && !self.sized && self.hooks.window_size.is_none() {
            if let Some((w, h)) = upright {
                // The size `open` gives the window of an image it has whole.
                self.sized = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                    (w as f32 + 2.0 * super::chrome::CELL.x).clamp(640.0, 1400.0),
                    (h as f32 + 121.0).clamp(420.0, 940.0),
                )));
            }
        }
        let physical = self.physical;
        let mut lines: Vec<(String, Color32)> = Vec::new();
        // A stream can be shown as bytes instead (06 §7.3): the hex window reads only what it
        // shows.
        let hex_view = self.switch.is_some();
        if ask.is_some() && self.preview {
            // 02 §4.3: a preview asks nothing — Enter opens it, and the viewer asks then.
            lines.push((OVER_PREVIEW.to_string(), ui.visuals().text_color()));
        } else if let Some(ask) = ask {
            let color = if ask.exceeds(physical) {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().warn_fg_color
            };
            // In the browser's viewer Hex view is view 2, H its alias (08 §8). In a window of
            // its own walking its folder, Esc opens the folder (M40-esc).
            let keys = match (hex_view, self.in_viewer) {
                (true, true) => "Continue (Enter) · Hex view (2)",
                (true, false) => "Continue (Enter) · Hex view (H)",
                (false, _) => "Continue (Enter)",
            };
            let esc = match walk::esc_to_folder(&ctx) {
                true => "Folder (Esc)",
                false => "Close (Esc)",
            };
            lines.push((format!("{} — {keys} · {esc}", ask.line(physical)), color));
        }
        if let Some(held) = &held {
            lines.push((held.clone(), ui.visuals().text_color()));
        }
        if let Some(warning) = warning {
            lines.push((warning, ui.visuals().error_fg_color));
        }
        let mut hex_view_pressed = false;
        if !self.preview {
            if ask.is_some() && super::plain_key(&ctx, Key::Enter) {
                self.load.go();
            }
            if ask.is_some() && hex_view && super::plain_key(&ctx, Key::H) {
                hex_view_pressed = true;
            }
            // Full screen kept from the image before (08 §4a): `F` or Esc leaves it first.
            let leave = zoom::pressed_once(&ctx, Key::F, egui::Modifiers::NONE)
                || (self.kept.full && super::plain_key(&ctx, Key::Escape));
            // `0` while it loads: the image comes contained or filling as it says.
            if zoom::pressed_once(&ctx, Key::Num0, egui::Modifiers::NONE) {
                self.kept.fill = !self.kept.fill;
            }
            // `R` / `L` while it loads: the image comes turned by them, as an edit (VW-orient).
            if zoom::pressed_once(&ctx, Key::R, egui::Modifiers::NONE) {
                self.turns = (self.turns + 1) % 4;
            }
            if zoom::pressed_once(&ctx, Key::L, egui::Modifiers::NONE) {
                self.turns = (self.turns + 3) % 4;
            }
            if leave {
                self.kept.full = !self.kept.full;
            } else if !walk::esc_to_folder(&ctx) && super::plain_key(&ctx, Key::Escape) {
                // Esc stops the read and keeps nothing (06 §8). In a window of its own walking
                // its folder Esc is left to the walk: the window becomes the browser's preview of
                // the file there, its read stopped as a preview's, kept (M40-esc).
                self.stop();
                super::request_close(&ctx);
            }
            if self.kept.full {
                super::full_screen(&ctx, super::Display::Current);
            }
            // ← / →: on to the folder's next image without waiting for this one (08 §4a).
            for (key, step) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                if zoom::exactly(&ctx, key, egui::Modifiers::NONE) {
                    self.step = Some(step);
                }
            }
            super::own_keys_shown(ui, &[], !self.kept.full);
            let said = match &self.told {
                Some(told) => Status {
                    text: format!("{line} · {}", told.text),
                    error: told.error,
                },
                None => Status::info(line.clone()),
            };
            egui::Panel::bottom("status").show(ui, |ui| {
                ui.add_space(2.0);
                ui.horizontal(|ui| said.show(ui));
                ui.add_space(2.0);
            });
            if !lines.is_empty() {
                egui::Panel::bottom("disclosures").show(ui, |ui| {
                    ui.add_space(2.0);
                    super::disclosures(ui, &lines);
                    ui.add_space(2.0);
                });
            }
        }
        let full = self.kept.full && !self.preview;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let outer = ui.max_rect();
                let panel = match full {
                    true => outer,
                    false => {
                        super::chrome::frame(&ui.painter_at(outer), outer, TITLE, !self.preview)
                    }
                };
                ui.allocate_rect(panel, Sense::hover());
                let painter = ui.painter_at(panel);
                painter.rect_filled(panel, 0.0, super::chrome::PALETTE.picture_back);
                self.drawn = if probed { Drawn::Lines } else { Drawn::Nothing };
                if let (Some((which, picture)), Some((w, h))) = (sketch, upright) {
                    let src = Vec2::new(w as f32, h as f32);
                    let scale = (panel.width() / src.x).min(panel.height() / src.y);
                    let disp = Rect::from_center_size(panel.center(), src * scale);
                    let here = textures_of(&ctx);
                    if self.tex.as_ref().is_none_or(|(of, _)| *of != which) || self.tex_in != here {
                        let tex = ctx.load_texture(
                            "image-loading",
                            color_image(&picture),
                            egui::TextureOptions::LINEAR,
                        );
                        self.tex = Some((which, tex));
                        self.tex_in = here;
                    }
                    if let Some((_, tex)) = &self.tex {
                        painter.image(
                            tex.id(),
                            disp,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        self.drawn = Drawn::Sketch(which);
                    }
                }
                if self.preview {
                    // A preview has no rows of its own: its lines are over the picture.
                    let mut at = panel.left_top() + Vec2::splat(6.0);
                    for (text, color) in std::iter::once((line.clone(), ui.visuals().text_color()))
                        .chain(lines.iter().cloned())
                    {
                        let galley = painter.layout(
                            text,
                            egui::TextStyle::Monospace.resolve(ui.style()),
                            color,
                            panel.width() - 12.0,
                        );
                        let height = galley.size().y;
                        painter.galley(at, galley, color);
                        at.y += height + 2.0;
                    }
                }
            });
        self.asked = ask.is_some() || held.is_some();
        if probed && !self.first {
            if let Some(source) = &self.source {
                source.mark(Mark::First);
            }
            self.first = true;
        }
        if hex_view_pressed {
            self.give_way(&ctx, None);
        }
    }
}

impl super::Window for Streaming {
    fn ui(&mut self, ui: &mut egui::Ui) {
        if let Some(broken) = &mut self.broken {
            return broken.ui(ui);
        }
        if self.image.is_none() {
            let ctx = ui.ctx().clone();
            let mut slot = self.load.ctx.lock().unwrap_or_else(|p| p.into_inner());
            if slot.is_none() {
                *slot = Some(ctx.clone());
            }
            drop(slot);
            self.hex_opened(&ctx);
            self.finish(&ctx);
        }
        match &mut self.image {
            Some(image) => image.ui(ui),
            None => self.loading(ui),
        }
    }

    /// The complete image; with `loading=1` (06 §11) the first frame with a picture from the
    /// stream — the thumbnail, else a picture of the bytes so far where the format gives one —
    /// or the size line where it gives none; and the memory line, which a scripted run cannot
    /// answer, as a preview held at its budget (both read no more until the hand-over).
    fn ready(&self) -> bool {
        if let Some(image) = &self.image {
            return image.ready();
        }
        if self.broken.is_some() {
            return true;
        }
        if self.asked {
            return true;
        }
        if !self.hooks.state.loading {
            return false;
        }
        let progress = self.load.progress();
        let sketches = progress
            .header
            .as_ref()
            .is_some_and(|h| h.thumb.is_some() || (h.has_partials() && self.load.budget >= h.need));
        match self.drawn {
            Drawn::Nothing => false,
            Drawn::Lines => !sketches,
            Drawn::Sketch(_) => true,
        }
    }

    fn keys(&self) -> &'static [super::chrome::FKey] {
        match &self.image {
            Some(image) => super::Window::keys(image.as_ref()),
            None => &[],
        }
    }

    /// The hand-over (`false`) wakes a loader held at its preview's budget: it reads on, or asks
    /// its memory line, as the window does.
    fn set_preview(&mut self, on: bool) {
        self.preview = on;
        self.load.preview.store(on, Ordering::SeqCst);
        self.load.moved.notify_all();
        if let Some(image) = &mut self.image {
            image.set_preview(on);
        }
    }

    /// The preview's host stops its read (the bar left its file, 02 §4.4): what it drew stays,
    /// nothing more is asked of the stream. Whether a read was under way — one that has every
    /// byte (only a picture of them or the decode left) asks nothing more, and goes on: stopped,
    /// it would throw away what it fetched.
    fn stop_reading(&mut self) -> bool {
        let failed = self.failure().is_some();
        // Decided and set under the lock the loader moves from its read to its decode under:
        // a stop never cuts a decode short, and one that comes as the read ends keeps it.
        let progress = self.load.progress();
        let waits = progress.done.is_some()
            || progress.ask.is_some()
            || progress.held.is_some()
            || progress.decoding
            || progress.loaded >= self.size;
        let reading = self.image.is_none()
            && self.broken.is_none()
            && !waits
            && !self.load.cancel.load(Ordering::SeqCst)
            && !failed;
        if reading {
            self.load.cancel.store(true, Ordering::SeqCst);
        }
        drop(progress);
        #[cfg(test)]
        if self
            .load
            .last_step
            .compare_exchange(2, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            // Tests: the read's last step lands, and its loader decides, between this look and
            // the stop below.
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                let progress = self.load.progress();
                if progress.ended || progress.decoding {
                    break;
                }
                drop(progress);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        if reading {
            self.stop();
        }
        reading
    }

    /// The bar is back on its file before the display committed (02 §4.4): a read
    /// [`Self::stop_reading`] stopped goes on in this window, on the same stream, from where it
    /// stopped — a loader of its own takes the bytes, the reader and the marks the stopped one
    /// kept ([`Load::again`]), so no range crosses twice, and the picture drawn stays until it
    /// makes a newer one. Whether it did: not on a stream that is not live any more (the file
    /// changed, or another took its name, while the bar was away) — the preview is made again.
    fn resume_reading(&mut self) -> bool {
        let live = (self.source.as_ref()).is_some_and(|s| s.state() == crate::stream::State::Live);
        let stopped = self.image.is_none()
            && self.broken.is_none()
            && self.hex_opening.is_none()
            && self.load.cancel.load(Ordering::SeqCst)
            && self.failure().is_none()
            && live;
        let Some(source) = self.source.clone().filter(|_| stopped) else {
            return false;
        };
        let load = Load::again(&self.load);
        if start_loader(Input::Stream(source), &load, self.title.clone()).is_err() {
            return false;
        }
        self.load = load;
        true
    }

    /// Its image, once it has one, decides; still loading, it is the preview now — its read,
    /// stopped as a preview's is, kept for the preview to read on from (M40-esc). Not one that
    /// failed, or gives way to the hex window.
    fn become_preview(&mut self) -> Option<bool> {
        let can = match &mut self.image {
            Some(image) => image.become_preview().is_some(),
            None => self.broken.is_none() && self.hex_opening.is_none() && self.failure().is_none(),
        };
        if !can {
            return None;
        }
        // A preview as the browser makes one (`embed_stream_preview`): none of the run's hooks
        // or keys, not a window of its own (it never sizes the window it is drawn in), and the
        // `R` / `L` pressed while it loaded gone, as base's Esc kept nothing (06 §8).
        (self.hooks, self.standalone, self.sized, self.turns) = (Hooks::default(), false, true, 0);
        self.script.clear();
        self.set_preview(true);
        Some(self.stop_reading())
    }

    /// A file at a revision: the image window it becomes is told so (it has no save of its
    /// own before that). Where it gives way to the hex window, that window's host tells it.
    fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
        if let Some(image) = &mut self.image {
            image.set_read_only(read_only);
        }
    }

    fn set_shown(&mut self, shown: bool) {
        if let Some(source) = &self.source {
            source.set_visible(shown);
        }
    }

    fn follow(&mut self, link: &crate::remote::link::Watch) {
        if let Some(source) = &self.source {
            source.follow(link);
        }
    }

    fn set_in_viewer(&mut self, in_viewer: bool) {
        self.in_viewer = in_viewer;
    }

    fn view_state(&mut self) -> crate::view_keys::State {
        match (&mut self.image, &mut self.broken) {
            (Some(image), _) => image.view_state(),
            (None, Some(broken)) => broken.view_state(),
            (None, None) if self.kept.full && !self.preview => crate::view_keys::State::FullScreen,
            (None, None) => crate::view_keys::State::Free,
        }
    }

    fn key_lines(&self) -> Vec<(String, String)> {
        match &self.image {
            Some(image) => image.key_lines(),
            None => Vec::new(),
        }
    }

    fn full_screen(&self) -> bool {
        match (&self.image, &self.broken) {
            (Some(image), _) => image.full_screen(),
            (None, Some(broken)) => broken.full_screen(),
            (None, None) => self.kept.full && !self.preview,
        }
    }

    /// The loading window passes ← / → on too, to the image once it is there; before that, the
    /// arrows it took ([`Streaming::loading`]).
    fn take_step(&mut self) -> Option<i8> {
        match (&mut self.image, &mut self.broken) {
            (Some(image), _) => image.take_step(),
            (None, Some(broken)) => broken.take_step(),
            (None, None) => self.step.take(),
        }
    }

    fn kept(&self) -> super::Kept {
        match (&self.image, &self.broken) {
            (Some(image), _) => image.kept(),
            (None, Some(broken)) => broken.kept(),
            (None, None) => self.kept,
        }
    }

    /// Told to an image a folder step opens (08 §4a): it keeps the view and, should it not
    /// decode, says so in place.
    fn keep(&mut self, kept: super::Kept) {
        self.kept = kept;
        self.stepped = true;
        if let Some(image) = &mut self.image {
            super::Window::keep(image.as_mut(), kept);
        }
    }

    fn tell(&mut self, line: Status) {
        match (&mut self.image, &mut self.broken) {
            (Some(image), _) => image.tell(line),
            (None, Some(broken)) => broken.tell(line),
            (None, None) => self.told = Some(line),
        }
    }

    fn hold(&mut self) -> crate::views::Hold {
        match &mut self.image {
            Some(image) => image.hold(),
            None => crate::views::Hold::Clean,
        }
    }

    fn discard(&mut self) {
        if let Some(image) = &mut self.image {
            image.discard();
        }
    }

    fn saves_landed(&self) -> u64 {
        self.image.as_ref().map_or(0, |image| image.saves_landed())
    }

    fn journal_end(&self) -> Option<super::JournalEnd> {
        Some(self.journal_end.clone())
    }

    fn close_requested(&mut self) -> bool {
        match &mut self.image {
            Some(image) => image.close_requested(),
            None => {
                self.stop();
                true
            }
        }
    }

    fn failure(&self) -> Option<String> {
        self.failed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

/// Opens the image at `origin` through `source` (06 §7.3): the window shows the header's size
/// and thumbnail before the file is read, and nothing is fetched to open it. With
/// `SOPEN_AUTOSAVE` there is no window: the file is read, the state applied and saved.
/// `notices` are shown whole in the window's rows, as [`open`] shows them. `switch`: the window
/// becomes the hex window, on the same stream, where the image gives way to it (Hex view, a file
/// that does not decode); `None` keeps the failure as an error.
pub fn open_stream(
    mut origin: Origin,
    source: Source,
    cache_root: &Path,
    hooks: &Hooks,
    notices: Vec<String>,
    switch: Option<HexSwitch>,
    walk: Option<walk::Walk>,
) -> Result<Outcome> {
    if hooks.autosave {
        // No window, and nobody to ask: the run was told to save.
        let loaded = load_input(Input::Stream(source), &Load::windowless())?;
        origin.at.sha256 = loaded.sha256;
        let file = ImageFile::new(origin, loaded.bytes, cache_root);
        let (mut doc, mut sel, mut block) = (loaded.doc, Selection::default(), DEFAULT_BLOCK);
        apply_state(&mut doc, &mut sel, &mut block, hooks)?;
        return autosave(file, &doc, hooks);
    }
    let input = Input::Stream(source);
    let window =
        Streaming::new(input, origin, cache_root, hooks, notices, probe::BUDGET)?.switching(switch);
    run_streaming(window, hooks, walk)
}

/// The loading window in a window of its own, as [`open`] runs the image window — and, where
/// it gives way, the hex window in the same window ([`Switching`]).
fn run_streaming(
    mut window: Streaming,
    hooks: &Hooks,
    walk: Option<walk::Walk>,
) -> Result<Outcome> {
    window.script = keys_hook()?;
    let title = window.title.clone();
    let failed = window.failed.clone();
    let own = own_host(window, hooks, walk);
    let run = match own.window {
        Own::Walking(w) => super::run_window(&title, LOADING_SIZE, *w, hooks),
        Own::Alone(w) => super::run_window(&title, LOADING_SIZE, *w, hooks),
    };
    // Never exit with a write in flight without its outcome on the terminal, nor before
    // Discard's end of a journal is on disk — of any image the window showed.
    let mut outcome = walk::settle_all(&own.settles, true);
    super::hex::finish(&own.hex_leftover, &own.hex_outcome);
    outcome.merge(
        own.hex_outcome
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone(),
    );
    run?;
    if let Some(why) = failed.lock().unwrap_or_else(|p| p.into_inner()).take() {
        bail!(why);
    }
    Ok(outcome)
}

/// The window [`run_streaming`] runs: walking its folder, or alone (a remote file without a
/// walk given).
enum Own {
    Walking(Box<walk::Walking>),
    Alone(Box<Switching>),
}

/// The window [`run_streaming`] runs, and how what it wrote ends.
struct OwnHost {
    window: Own,
    settles: walk::Settles,
    hex_outcome: Arc<Mutex<Outcome>>,
    hex_leftover: Arc<Mutex<Option<super::hex::Job>>>,
}

/// The loading window in a window of its own: in a [`Switching`] (where it gives way to the hex
/// window), walking its folder with ← / → (08 §4a) — over `walk` for a remote file, a local
/// file's own folder else (the memory question's route too) — and every image's writes.
fn own_host(mut window: Streaming, hooks: &Hooks, walk: Option<walk::Walk>) -> OwnHost {
    window.standalone = true;
    let abs = window.parts.as_ref().map(|(origin, ..)| origin.abs.clone());
    let walk = walk.or_else(|| match &window.parts {
        Some((origin, cache_root, _)) if origin.is_local() => {
            Some(walk::Walk::local(cache_root.clone(), hooks.clone()))
        }
        _ => None,
    });
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    let host = Switching {
        switch: window.switch.clone(),
        failed: window.failed.clone(),
        image: Some(window),
        hex: None,
        hooks: hooks.clone(),
        hex_outcome: Arc::default(),
        hex_leftover: Arc::default(),
    };
    let (hex_outcome, hex_leftover) = (host.hex_outcome.clone(), host.hex_leftover.clone());
    let first: Box<dyn FnMut(bool) -> Option<Outcome>> =
        Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait));
    let (window, settles) = match walk.zip(abs) {
        Some((walk, abs)) => {
            let (walking, settles) = walk::Walking::new(Box::new(host), abs, walk, first);
            (Own::Walking(Box::new(walking)), settles)
        }
        None => {
            let settles = std::rc::Rc::new(std::cell::RefCell::new(vec![first]));
            (Own::Alone(Box::new(host)), settles)
        }
    };
    OwnHost {
        window,
        settles,
        hex_outcome,
        hex_leftover,
    }
}

/// [`open_stream`]'s window: the loading window (then the image window), or — once it gave
/// way (06 §7.3) — the hex window on the same stream, in the same window, as the binary dialog
/// becomes the hex window.
struct Switching {
    image: Option<Streaming>,
    hex: Option<super::hex::HexWindow>,
    switch: Option<HexSwitch>,
    hooks: Hooks,
    hex_outcome: Arc<Mutex<Outcome>>,
    hex_leftover: Arc<Mutex<Option<super::hex::Job>>>,
    /// The image window's: why the file cannot be shown (the hex window not opening is said
    /// here too).
    failed: Arc<Mutex<Option<String>>>,
}

impl Switching {
    /// The image window gave way: the hex window from now on.
    fn swap(&mut self, ctx: &egui::Context) {
        let Some((file, notices, _)) = self.switch.as_ref().and_then(HexSwitch::take) else {
            return;
        };
        // A file at a revision stays one in the hex window.
        let read_only = self.image.as_ref().is_some_and(|image| image.read_only);
        self.image = None;
        let made = super::hex::embedded(
            file,
            &self.hooks,
            notices,
            self.hex_outcome.clone(),
            self.hex_leftover.clone(),
        );
        match made {
            Ok(mut window) => {
                super::Window::set_read_only(&mut window, read_only);
                // Hosted (M40-esc: the browser's viewer, after Enter on the preview it was
                // given), the window is the host's: not resized.
                if self.hooks.window_size.is_none() && !super::hosted(ctx) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(
                        super::hex::WINDOW.into(),
                    ));
                }
                self.hex = Some(window);
            }
            Err(e) => {
                *self.failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(format!("{e:#}"));
                super::request_close(ctx);
            }
        }
        ctx.request_repaint();
    }

    fn window(&self) -> Option<&dyn super::Window> {
        match (&self.hex, &self.image) {
            (Some(hex), _) => Some(hex),
            (None, Some(image)) => Some(image),
            (None, None) => None,
        }
    }
}

impl super::Window for Switching {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        match (&mut self.hex, &mut self.image) {
            (Some(hex), _) => hex.ui(ui),
            (None, Some(image)) => image.ui(ui),
            (None, None) => {}
        }
        // A preview (M40-esc: the browser's, given this window) never gives way to the hex
        // window here: its host's viewer does, on Enter.
        let previewing = self.image.as_ref().is_some_and(|image| image.preview);
        if self.hex.is_none() && !previewing {
            self.swap(&ctx);
        }
    }

    // The browser Esc made of the window takes its image as its file's preview (M40-esc): the
    // preview's hooks are the image's; the hex window it gave way to is never one.
    fn become_preview(&mut self) -> Option<bool> {
        let previews = match (&mut self.hex, &mut self.image) {
            (None, Some(image)) => image.become_preview(),
            _ => None,
        };
        // The hex window it may still give way to is made with none of the run's hooks either.
        if previews.is_some() {
            self.hooks = Hooks::default();
        }
        previews
    }

    fn set_preview(&mut self, on: bool) {
        if let Some(image) = &mut self.image {
            image.set_preview(on);
        }
    }

    fn stop_reading(&mut self) -> bool {
        self.image
            .as_mut()
            .is_some_and(|image| image.stop_reading())
    }

    fn resume_reading(&mut self) -> bool {
        self.image
            .as_mut()
            .is_some_and(|image| image.resume_reading())
    }

    fn set_shown(&mut self, shown: bool) {
        if let Some(image) = &mut self.image {
            image.set_shown(shown);
        }
    }

    fn set_in_viewer(&mut self, in_viewer: bool) {
        if let Some(image) = &mut self.image {
            image.set_in_viewer(in_viewer);
        }
    }

    fn ready(&self) -> bool {
        self.window().is_none_or(super::Window::ready)
    }

    fn keys(&self) -> &'static [super::chrome::FKey] {
        self.window().map_or(&[], super::Window::keys)
    }

    fn set_read_only(&mut self, read_only: bool) {
        if let Some(image) = &mut self.image {
            image.set_read_only(read_only);
        }
        if let Some(hex) = &mut self.hex {
            hex.set_read_only(read_only);
        }
    }

    fn close_requested(&mut self) -> bool {
        match (&mut self.hex, &mut self.image) {
            (Some(hex), _) => hex.close_requested(),
            (None, Some(image)) => image.close_requested(),
            (None, None) => true,
        }
    }

    fn discard(&mut self) {
        match (&mut self.hex, &mut self.image) {
            (Some(hex), _) => hex.discard(),
            (None, Some(image)) => image.discard(),
            (None, None) => {}
        }
    }

    fn failure(&self) -> Option<String> {
        self.failed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn key_lines(&self) -> Vec<(String, String)> {
        match (&self.hex, &self.image) {
            (None, Some(image)) => image.key_lines(),
            _ => Vec::new(),
        }
    }

    /// The image's (08 §4a); the hex window it gave way to has none of them.
    fn full_screen(&self) -> bool {
        self.hex.is_none() && self.image.as_ref().is_some_and(|i| i.full_screen())
    }

    fn take_step(&mut self) -> Option<i8> {
        match (&self.hex, &mut self.image) {
            (None, Some(image)) => image.take_step(),
            _ => None,
        }
    }

    fn kept(&self) -> super::Kept {
        match (&self.hex, &self.image) {
            (None, Some(image)) => image.kept(),
            _ => super::Kept::default(),
        }
    }

    fn tell(&mut self, line: Status) {
        if let (None, Some(image)) = (&self.hex, &mut self.image) {
            image.tell(line);
        }
    }

    fn hold(&mut self) -> crate::views::Hold {
        match (&mut self.hex, &mut self.image) {
            (Some(hex), _) => hex.hold(),
            (None, Some(image)) => image.hold(),
            (None, None) => crate::views::Hold::Clean,
        }
    }

    fn view_state(&mut self) -> crate::view_keys::State {
        match (&mut self.hex, &mut self.image) {
            (Some(hex), _) => hex.view_state(),
            (None, Some(image)) => image.view_state(),
            (None, None) => crate::view_keys::State::Free,
        }
    }
}

/// [`embed`] for a local image whose decode must be asked about first (06 §7.3: the memory line
/// "applies to local images too"): the window asks — Continue, Hex view, Close — then decodes
/// on a worker of its own and becomes the image window. `switch` (a [`HexSwitch::local`] of the
/// file) is where it gives way to the hex window: Hex view, or a file that does not decode.
pub fn embed_asking(
    file: ImageFile,
    notices: Vec<String>,
    switch: Option<HexSwitch>,
) -> Result<super::Embedded> {
    let ImageFile {
        origin,
        original,
        cache_root,
        ..
    } = file;
    let bytes = Arc::try_unwrap(original).unwrap_or_else(|shared| (*shared).clone());
    let hooks = Hooks::default();
    let window = Streaming::new(
        Input::Bytes(bytes),
        origin,
        &cache_root,
        &hooks,
        notices,
        probe::BUDGET,
    )?
    .switching(switch);
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    Ok(super::Embedded {
        window: Box::new(window),
        settle: Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait)),
    })
}

/// [`embed`] for an image read through `source` (06 §7.3): the window to host while the file
/// streams in, which becomes the image window once it is whole. Where the image gives way to
/// the hex window (Hex view, a file that does not decode) it leaves the hex window's file in
/// `switch` for its host to show; a file that cannot be shown otherwise asks to be closed and
/// says why ([`super::Window::failure`]).
pub fn embed_stream(
    origin: Origin,
    source: Source,
    cache_root: &Path,
    notices: Vec<String>,
    switch: Option<HexSwitch>,
) -> Result<super::Embedded> {
    let hooks = Hooks::default();
    let input = Input::Stream(source);
    let window = Streaming::new(input, origin, cache_root, &hooks, notices, probe::BUDGET)?
        .switching(switch);
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    Ok(super::Embedded {
        window: Box::new(window),
        settle: Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait)),
    })
}

/// [`embed_stream`] as a preview in the file browser (02 §4.2, M40): told it is one before its
/// loader runs — the thumbnail, then the pictures of the bytes so far as they arrive, the whole
/// image once it is in, read to its end while the bar rests; a picture over `pixels` (the
/// preview's budget, 02 §4.3; `None`: lifted) and a file or a decode the window would ask about
/// (06 §7.3) read nothing past their header and say `Enter opens it`. Its hand-over
/// ([`super::Window::set_preview`] `false`) is the same window, reading on: the memory line is
/// asked then, and `switch` is where it gives way to the hex window from then on.
pub fn embed_stream_preview(
    origin: Origin,
    source: Source,
    cache_root: &Path,
    switch: HexSwitch,
    pixels: Option<u64>,
) -> Result<super::Embedded> {
    let input = Input::Stream(source);
    let load = Load::previewing(probe::BUDGET, pixels);
    let hooks = Hooks::default();
    let window =
        Streaming::on(input, origin, cache_root, &hooks, Vec::new(), load)?.switching(Some(switch));
    let (outcome, leftover) = (window.outcome.clone(), window.leftover.clone());
    let journal_end = window.journal_end.clone();
    Ok(super::Embedded {
        window: Box::new(window),
        settle: Box::new(move |wait| settle(&leftover, &journal_end, &outcome, wait)),
    })
}

#[cfg(test)]
mod edit_tests;

#[cfg(test)]
mod trail_tests;

#[cfg(test)]
mod turn_tests;

#[cfg(test)]
mod save_tests;

#[cfg(test)]
mod input_tests;

/// Its fixtures (a stored-deflate PNG, a progressive JPEG with an Exif thumbnail) are the
/// browser's preview tests' too (M40).
#[cfg(test)]
pub(crate) mod stream_tests;

#[cfg(test)]
mod robustness_tests;

#[cfg(test)]
mod preview_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::{LocalFs, RemoteFs};
    use crate::testutil::NoReplace;
    use image::{GenericImageView, Rgb, Rgba};
    use std::time::SystemTime;

    fn gradient(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgba8(ImageBuffer::from_fn(w, h, |x, y| {
            Rgba([(x * 7) as u8, (y * 5) as u8, ((x + y) * 3) as u8, 255])
        }))
    }

    fn png_bytes(img: &DynamicImage) -> Vec<u8> {
        encode(img, ImageFormat::Png, None, None).unwrap().bytes
    }

    #[test]
    fn crop_keeps_the_selected_pixels() {
        let img = gradient(40, 30);
        let mut doc = Doc::decode(&png_bytes(&img)).unwrap();
        assert_eq!(doc.crop([5, 7, 21, 11]).unwrap(), "cropped to 21×11");
        assert_eq!(doc.size(), (21, 11));
        assert_eq!(doc.img.get_pixel(0, 0), img.get_pixel(5, 7));
        assert_eq!(doc.img.get_pixel(20, 10), img.get_pixel(25, 17));
        assert!(
            doc.crop([10, 0, 20, 5]).is_err(),
            "outside the cropped image"
        );
    }

    #[test]
    fn pixelize_averages_cells_and_leaves_the_rest() {
        let img = DynamicImage::ImageRgb8(ImageBuffer::from_fn(8, 4, |x, _| {
            Rgb([if x % 2 == 0 { 0 } else { 200 }, 10, 20])
        }));
        let mut px = img.clone();
        // 5 px wide region with 2 px blocks: cells at x=1..3, 3..5, and a clipped 5..6.
        pixelize(&mut px, [1, 0, 5, 4], 2);
        assert_eq!(px.get_pixel(0, 0), img.get_pixel(0, 0), "outside untouched");
        assert_eq!(px.get_pixel(7, 3), img.get_pixel(7, 3), "outside untouched");
        assert_eq!(px.get_pixel(1, 0).0, [100, 10, 20, 255]);
        assert_eq!(px.get_pixel(2, 3).0, [100, 10, 20, 255]);
        assert_eq!(
            px.get_pixel(5, 2).0,
            [200, 10, 20, 255],
            "clipped edge cell"
        );
        assert_eq!(px.color(), image::ColorType::Rgb8, "pixel type kept");
    }

    #[test]
    fn pixelize_keeps_sixteen_bit_precision() {
        let img = DynamicImage::ImageLuma16(ImageBuffer::from_fn(4, 1, |x, _| {
            image::Luma([[1000u16, 1001, 60000, 60003][x as usize]])
        }));
        let mut px = img.clone();
        pixelize(&mut px, [0, 0, 4, 1], 2);
        let DynamicImage::ImageLuma16(buf) = px else {
            panic!("variant changed")
        };
        assert_eq!(buf.as_raw(), &[1001, 1001, 60002, 60002]);
    }

    #[test]
    fn undo_redo_and_dirty_tracking() {
        let mut doc = Doc::decode(&png_bytes(&gradient(20, 20))).unwrap();
        assert!(!doc.dirty() && !doc.can_undo());
        doc.pixelize([0, 0, 10, 10], 4).unwrap();
        doc.crop([0, 0, 5, 5]).unwrap();
        assert!(doc.dirty());
        let saved = doc.rev();
        doc.mark_saved(saved);
        assert!(!doc.dirty());
        assert!(doc.undo());
        assert_eq!(doc.size(), (20, 20));
        assert!(doc.dirty());
        assert!(doc.redo());
        assert_eq!(doc.size(), (5, 5));
        assert!(!doc.redo());
        doc.undo();
        doc.undo();
        assert!(!doc.can_undo());
        assert_eq!(
            doc.img,
            Doc::decode(&png_bytes(&gradient(20, 20))).unwrap().img
        );
    }

    /// Every format round-trips: same container, same colour type where the format holds it,
    /// and exact pixels for the lossless ones.
    #[test]
    fn encoders_round_trip_per_format() {
        let rgba = gradient(33, 17);
        let rgb = DynamicImage::ImageRgb8(rgba.to_rgb8());
        let rgb16 = DynamicImage::ImageRgb16(ImageBuffer::from_fn(9, 5, |x, y| {
            Rgb([x as u16 * 7001, y as u16 * 13007, 65535])
        }));
        let cases: [(ImageFormat, &DynamicImage, image::ColorType, bool); 8] = [
            (ImageFormat::Png, &rgba, image::ColorType::Rgba8, true),
            (ImageFormat::Png, &rgb16, image::ColorType::Rgb16, true),
            (ImageFormat::WebP, &rgba, image::ColorType::Rgba8, true),
            (ImageFormat::WebP, &rgb, image::ColorType::Rgb8, true),
            (ImageFormat::Bmp, &rgb, image::ColorType::Rgb8, true),
            (ImageFormat::Tiff, &rgba, image::ColorType::Rgba8, true),
            (ImageFormat::Tiff, &rgb16, image::ColorType::Rgb16, true),
            (ImageFormat::Jpeg, &rgb, image::ColorType::Rgb8, false),
        ];
        for (format, img, color, lossless) in cases {
            let bytes = encode(img, format, None, None).unwrap().bytes;
            let back = Doc::decode(&bytes).unwrap();
            assert_eq!(back.format, format, "{format:?}");
            assert_eq!(back.img.color(), color, "{format:?} colour type");
            assert_eq!(back.size(), (img.width(), img.height()), "{format:?}");
            if lossless {
                assert_eq!(back.img.as_bytes(), img.as_bytes(), "{format:?} pixels");
            } else {
                // JPEG q95 on a smooth gradient: every channel within a few levels.
                let worst = back
                    .img
                    .to_rgb8()
                    .as_raw()
                    .iter()
                    .zip(img.to_rgb8().as_raw())
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap();
                assert!(worst <= 12, "{format:?} worst channel error {worst}");
            }
        }
    }

    #[test]
    fn gif_static_saves_and_animated_is_read_only() {
        let still = encode(&gradient(10, 10), ImageFormat::Gif, None, None)
            .unwrap()
            .bytes;
        let doc = Doc::decode(&still).unwrap();
        assert_eq!(doc.format, ImageFormat::Gif);
        assert!(doc.read_only.is_none());
        assert!(doc.encode().is_ok());

        let mut anim = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut anim);
            for shade in [10u8, 200] {
                let frame = image::RgbaImage::from_pixel(6, 6, Rgba([shade, 0, 0, 255]));
                enc.encode_frame(image::Frame::new(frame)).unwrap();
            }
        }
        let mut doc = Doc::decode(&anim).unwrap();
        let reason = doc.read_only.clone().expect("animated GIF is read-only");
        assert!(reason.contains("animated GIF"), "{reason}");
        assert_eq!(doc.img.get_pixel(0, 0).0[0], 10, "frame 1 shown");
        assert!(doc.crop([0, 0, 2, 2]).is_err());
        assert!(doc.encode().unwrap_err().to_string().contains("read-only"));
    }

    /// A copy of a one-page little-endian TIFF with its first page linked in again as page 2
    /// (both pages share the strip data — a valid two-page file).
    fn two_page_tiff(one: &[u8]) -> Vec<u8> {
        assert_eq!(&one[..4], b"II*\0");
        let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
        let u32_at = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let ifd0 = u32_at(one, 4) as usize;
        let n = u16_at(one, ifd0);
        let next_at = ifd0 + 2 + 12 * n;
        assert_eq!(u32_at(one, next_at), 0, "one page");
        let mut out = one.to_vec();
        if out.len() % 2 == 1 {
            out.push(0);
        }
        let ifd1 = out.len();
        out.extend_from_slice(&one[ifd0..next_at]);
        out.extend_from_slice(&0u32.to_le_bytes());
        out[next_at..next_at + 4].copy_from_slice(&(ifd1 as u32).to_le_bytes());
        out
    }

    #[test]
    fn tiff_page_count_reads_both_byte_orders_and_stops_on_garbage() {
        let one = encode(&gradient(4, 4), ImageFormat::Tiff, None, None)
            .unwrap()
            .bytes;
        assert_eq!(tiff_pages(&one, 10), 1);
        assert_eq!(tiff_pages(&two_page_tiff(&one), 10), 2);
        assert_eq!(tiff_pages(&two_page_tiff(&one), 1), 1, "limit");
        // Big-endian header, one IFD with no entries at offset 8.
        let mm = [b"MM\0*".as_slice(), &[0, 0, 0, 8], &[0, 0], &[0, 0, 0, 0]].concat();
        assert_eq!(tiff_pages(&mm, 10), 1);
        // An IFD whose "next" points at itself counts once.
        let mut lp = mm.clone();
        lp[10..14].copy_from_slice(&[0, 0, 0, 8]);
        assert_eq!(tiff_pages(&lp, 10), 1);
        assert_eq!(
            tiff_pages(b"II*\0\xff\xff\xff\x7f", 10),
            0,
            "offset past the end"
        );
        assert_eq!(tiff_pages(b"GIF89a", 10), 0);
    }

    #[test]
    fn multi_page_tiff_is_read_only() {
        let one = encode(&gradient(16, 8), ImageFormat::Tiff, None, None)
            .unwrap()
            .bytes;
        let single = Doc::decode(&one).unwrap();
        assert!(single.read_only.is_none(), "one page is editable");
        let two = two_page_tiff(&one);
        let mut doc = Doc::decode(&two).unwrap();
        assert_eq!(doc.size(), (16, 8), "page 1 shown");
        let reason = doc.read_only.clone().expect("two pages: read-only");
        assert!(reason.contains("multi-page TIFF"), "{reason}");
        assert!(doc.crop([0, 0, 4, 4]).is_err());
        assert!(doc.encode().is_err());
    }

    /// Exif with no tags (big-endian TIFF header, empty IFD).
    const EMPTY_EXIF: &[u8] = b"MM\x00\x2a\x00\x00\x00\x08\x00\x00\x00\x00\x00\x00";

    fn fake_icc() -> Vec<u8> {
        (0..=255u8).cycle().take(600).collect()
    }

    #[test]
    fn png_and_jpeg_keep_icc_and_exif() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            let src = DynamicImage::ImageRgb8(gradient(24, 16).to_rgb8());
            let made = encode(&src, format, Some(fake_icc()), Some(EMPTY_EXIF.to_vec())).unwrap();
            assert!(made.not_kept.is_empty(), "{format:?}: {:?}", made.not_kept);
            let doc = Doc::decode(&made.bytes).unwrap();
            assert_eq!(
                doc.icc.as_deref(),
                Some(fake_icc().as_slice()),
                "{format:?}"
            );
            assert_eq!(doc.exif.as_deref(), Some(EMPTY_EXIF), "{format:?}");
            assert_eq!(doc.not_kept_line(), None, "{format:?}");
            let saved = doc.encode().unwrap();
            assert!(
                saved.not_kept.is_empty(),
                "{format:?}: {:?}",
                saved.not_kept
            );
            let again = Doc::decode(&saved.bytes).unwrap();
            assert_eq!(again.icc, doc.icc, "{format:?} ICC round trip");
            assert_eq!(again.exif, doc.exif, "{format:?} Exif round trip");
        }
    }

    /// A profile or Exif the encoder refuses is not swallowed: the save goes on and says what
    /// it did not keep.
    #[test]
    fn encoder_refusals_are_reported() {
        let img = gradient(8, 8);
        let bmp = encode(&img, ImageFormat::Bmp, Some(fake_icc()), None).unwrap();
        assert_eq!(bmp.not_kept.len(), 1);
        assert!(
            bmp.not_kept[0].starts_with("ICC profile not kept: "),
            "{:?}",
            bmp.not_kept
        );
        let tiff = encode(&img, ImageFormat::Tiff, None, Some(EMPTY_EXIF.to_vec())).unwrap();
        assert!(
            tiff.not_kept[0].starts_with("Exif not kept: "),
            "{:?}",
            tiff.not_kept
        );
        let gif = encode(&img, ImageFormat::Gif, Some(fake_icc()), None).unwrap();
        assert!(gif.not_kept[0].starts_with("ICC profile not kept: "));
        assert!(
            !bmp.bytes.is_empty() && !tiff.bytes.is_empty(),
            "the save went on"
        );
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// `png` with `chunks` inserted before IEND.
    fn png_with_chunks(png: &[u8], chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let iend = png.len() - 12;
        let mut out = png[..iend].to_vec();
        for (kind, data) in chunks {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let typed: Vec<u8> = [kind.as_slice(), data].concat();
            out.extend_from_slice(&typed);
            out.extend_from_slice(&crc32(&typed).to_be_bytes());
        }
        out.extend_from_slice(&png[iend..]);
        out
    }

    /// XMP and text the encoder cannot write are named when the image opens and again in the
    /// save outcome — PNG (iTXt XMP + tEXt) and JPEG (APP1 XMP).
    #[test]
    fn xmp_and_text_chunks_are_reported_on_open_and_in_the_save_outcome() {
        let xmp = b"XML:com.adobe.xmp\0\0\0\0\0<x:xmpmeta xmlns:x='adobe:ns:meta/'/>";
        let png = png_with_chunks(
            &png_bytes(&gradient(16, 16)),
            &[(b"iTXt", xmp.as_slice()), (b"tEXt", b"Comment\0shot")],
        );
        let doc = Doc::decode(&png).unwrap();
        assert_eq!(
            doc.not_kept_line().as_deref(),
            Some("Save will not keep: XMP, 1 text chunk")
        );

        let jpeg = encode(&gradient(16, 16), ImageFormat::Jpeg, None, None)
            .unwrap()
            .bytes;
        let payload = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x='adobe:ns:meta/'/>";
        let mut with_xmp = jpeg[..2].to_vec();
        with_xmp.extend_from_slice(&[0xFF, 0xE1]);
        with_xmp.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        with_xmp.extend_from_slice(payload);
        with_xmp.extend_from_slice(&jpeg[2..]);
        let jdoc = Doc::decode(&with_xmp).unwrap();
        assert_eq!(
            jdoc.not_kept_line().as_deref(),
            Some("Save will not keep: XMP")
        );

        // The model's save outcome repeats it.
        let tmp = tempfile::tempdir().unwrap();
        let mut file = local_file(tmp.path(), "x.png", &png);
        let mut doc = Doc::decode(file.original()).unwrap();
        doc.pixelize([0, 0, 8, 8], 4).unwrap();
        let Saved::Written { not_kept, .. } = file.save(doc.encoder()).unwrap() else {
            panic!("expected Written")
        };
        assert_eq!(not_kept, ["not kept: XMP, 1 text chunk"]);
    }

    #[test]
    fn tiff_and_webp_xmp_are_found() {
        // Little-endian TIFF, one IFD with tags 270 (description) and 700 (XMP).
        let mut tiff = b"II*\0\x08\0\0\0\x02\0".to_vec();
        for tag in [270u16, 700] {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&[2, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        }
        tiff.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(
            foreign_metadata(&tiff, ImageFormat::Tiff),
            ["XMP", "1 text tag"]
        );
        let mut webp = b"RIFF\0\0\0\0WEBPVP8L".to_vec();
        webp.extend_from_slice(&3u32.to_le_bytes());
        webp.extend_from_slice(&[1, 2, 3, 0]);
        webp.extend_from_slice(b"XMP ");
        webp.extend_from_slice(&2u32.to_le_bytes());
        webp.extend_from_slice(b"<>");
        assert_eq!(foreign_metadata(&webp, ImageFormat::WebP), ["XMP"]);
        assert!(foreign_metadata(b"\x89PNG\r\n\x1a\n", ImageFormat::Png).is_empty());
    }

    #[test]
    fn exif_orientation_is_applied_and_cleared() {
        // A 4×2 JPEG tagged "rotate 90° clockwise" opens as 2×4, and the saved Exif no longer
        // asks viewers to rotate it again.
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 2, Rgb([90, 90, 90])));
        let exif: Vec<u8> = [
            b"MM\x00\x2a\x00\x00\x00\x08".as_slice(),
            &[0x00, 0x01],
            &[
                0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0x00, 0x00,
            ],
            &[0x00, 0x00, 0x00, 0x00],
        ]
        .concat();
        let bytes = encode(&img, ImageFormat::Jpeg, None, Some(exif))
            .unwrap()
            .bytes;
        let doc = Doc::decode(&bytes).unwrap();
        assert_eq!(doc.size(), (2, 4));
        let saved = Doc::decode(&doc.encode().unwrap().bytes).unwrap();
        assert_eq!(saved.size(), (2, 4), "not rotated twice");
    }

    fn local_file(dir: &Path, name: &str, bytes: &[u8]) -> ImageFile {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let abs = path.to_str().unwrap().to_string();
        let mut fs = LocalFs::new();
        let at = fs.stat(&abs).unwrap();
        let origin = Origin::new(Box::new(fs), None, None, abs, at);
        ImageFile::new(origin, bytes.to_vec(), &dir.join("cache"))
    }

    #[test]
    fn save_backs_up_then_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(30, 20));
        let mut file = local_file(tmp.path(), "a.png", &original);
        let mut doc = Doc::decode(file.original()).unwrap();
        doc.pixelize([0, 0, 16, 16], 8).unwrap();
        let encoded = doc.encode().unwrap().bytes;
        let Saved::Written { backup, .. } =
            file.save(|| Ok(Encoded::plain(encoded.clone()))).unwrap()
        else {
            panic!("expected Written")
        };
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        assert!(
            backup.starts_with(crate::cache::backup_root(&tmp.path().join("cache")).join("local"))
        );
        assert_eq!(std::fs::read(tmp.path().join("a.png")).unwrap(), encoded);
        // A second save in the same session goes over our own write and keeps the backup.
        doc.crop([0, 0, 10, 10]).unwrap();
        let second = doc.encode().unwrap().bytes;
        let Saved::Written { backup: again, .. } =
            file.save(|| Ok(Encoded::plain(second.clone()))).unwrap()
        else {
            panic!("expected Written")
        };
        assert_eq!(again, backup);
        assert_eq!(std::fs::read(tmp.path().join("a.png")).unwrap(), second);
        // Nothing left in the edits staging area.
        let edits = crate::cache::edits_root(&tmp.path().join("cache"));
        let left: Vec<_> = walk(&edits);
        assert!(left.is_empty(), "{left:?}");
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    out.extend(walk(&p));
                } else {
                    out.push(p);
                }
            }
        }
        out
    }

    /// Save order (spec §5): capability → backup (on disk before encoding starts) → encode →
    /// stage → replace.
    #[test]
    fn save_backs_up_before_encoding() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(30, 20));
        let mut file = local_file(tmp.path(), "a.png", &original);
        let backups = crate::cache::backup_root(&tmp.path().join("cache"));
        let edits = crate::cache::edits_root(&tmp.path().join("cache"));
        let mut seen_at_encode = Vec::new();
        let encoded = png_bytes(&gradient(30, 20).crop_imm(0, 0, 10, 10));
        let saved = file
            .save(|| {
                seen_at_encode = walk(&backups);
                assert!(walk(&edits).is_empty(), "nothing staged before encoding");
                Ok(Encoded::plain(encoded.clone()))
            })
            .unwrap();
        assert!(matches!(saved, Saved::Written { .. }), "{saved:?}");
        assert_eq!(
            seen_at_encode.len(),
            1,
            "backup existed when encoding began"
        );
        assert_eq!(std::fs::read(&seen_at_encode[0]).unwrap(), original);
        assert_eq!(std::fs::read(tmp.path().join("a.png")).unwrap(), encoded);
    }

    #[test]
    fn encode_failure_leaves_the_backup_and_the_original() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(30, 20));
        let mut file = local_file(tmp.path(), "a.png", &original);
        let err = file
            .save(|| Err(anyhow!("injected encoder failure")))
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("injected encoder failure"), "{msg}");
        assert!(msg.contains("backed up at"), "{msg}");
        let backups = walk(&crate::cache::backup_root(&tmp.path().join("cache")));
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read(&backups[0]).unwrap(), original);
        assert_eq!(std::fs::read(tmp.path().join("a.png")).unwrap(), original);
        assert!(walk(&crate::cache::edits_root(&tmp.path().join("cache"))).is_empty());
    }

    fn window_for(file: ImageFile, leftover: Arc<Mutex<Option<Job>>>) -> ImageWindow {
        let doc = Doc::decode(file.original()).unwrap();
        let mut w = ImageWindow::new(file, doc, Selection::default(), DEFAULT_BLOCK, Vec::new());
        w.leftover = leftover;
        w
    }

    /// Closing while a save runs never closes mid-write: the window stays until the save has
    /// reported. A window dropped anyway hands the in-flight save to `open`, which waits.
    #[test]
    fn close_waits_for_a_running_save() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(12, 12));
        let file = local_file(tmp.path(), "a.png", &original);
        let leftover: Arc<Mutex<Option<Job>>> = Arc::default();
        let mut w = window_for(file, leftover.clone());
        assert!(
            super::super::Window::close_requested(&mut w),
            "idle, clean: closes"
        );
        let (_tx, rx) = mpsc::channel();
        w.job = Some(Job {
            kind: JobKind::Save { close_after: false },
            rev: 0,
            rx,
        });
        assert!(!super::super::Window::close_requested(&mut w));
        assert!(w.close_when_done);
        assert!(!super::super::Window::close_requested(&mut w), "still not");
        // Said once, in the rows, however often closing is asked for.
        assert_eq!(w.pending_notices, Some(vec![CLOSES_AFTER_SAVE.to_string()]));
        drop(w);
        assert!(
            leftover.lock().unwrap().is_some(),
            "in-flight save handed over"
        );
    }

    /// Save (or Save copy) chosen in the close prompt closes the window only when what it wrote
    /// is the picture on screen: an edit made while it ran keeps the window open, says so, and
    /// asks again.
    #[test]
    fn close_after_save_waits_for_edits_made_during_the_save() {
        for copy in [false, true] {
            for newer in [false, true] {
                let case = format!("copy={copy} newer={newer}");
                let tmp = tempfile::tempdir().unwrap();
                let file = local_file(tmp.path(), "a.png", &png_bytes(&gradient(12, 12)));
                let mut w = window_for(file, Arc::default());
                w.doc.pixelize([0, 0, 4, 4], 2).unwrap();
                let (tx, rx) = mpsc::channel();
                w.job = Some(Job {
                    kind: if copy {
                        JobKind::SaveCopy { close_after: true }
                    } else {
                        JobKind::Save { close_after: true }
                    },
                    rev: w.doc.rev(),
                    rx,
                });
                if newer {
                    w.doc.pixelize([4, 4, 8, 8], 2).unwrap();
                }
                let done = if copy {
                    JobDone::Copy("box:/a.edited.png".to_string(), Vec::new())
                } else {
                    JobDone::Saved(Saved::Written {
                        remote: "box:/a.png".to_string(),
                        backup: PathBuf::from("/backup/a.png"),
                        notes: Vec::new(),
                        not_kept: Vec::new(),
                    })
                };
                tx.send(Ok(done)).unwrap();
                w.poll_job(&egui::Context::default());
                assert_eq!(w.close_ok, !newer, "{case}");
                assert_eq!(w.prompt, newer, "{case}: asks again");
                assert_eq!(
                    w.doc.unsaved(),
                    newer,
                    "{case}: the newer edit is still unsaved"
                );
                if newer {
                    assert!(
                        w.status.text.starts_with("newer edits are not saved"),
                        "{case}: {}",
                        w.status.text
                    );
                    // Cancel, then close again: still asked, never closed with the edit unsaved.
                    w.prompt = false;
                    assert!(!super::super::Window::close_requested(&mut w), "{case}");
                    assert!(
                        w.prompt && !w.close_ok,
                        "{case}: asks again on a second close"
                    );
                }
            }
        }
    }

    /// A close asked for during a plain Save / Save copy (not one chosen in the prompt) waits
    /// for it, then closes — unless an edit was made meanwhile: then it asks.
    #[test]
    fn a_close_during_a_plain_save_closes_after_it_unless_there_are_newer_edits() {
        for copy in [false, true] {
            for newer in [false, true] {
                let case = format!("copy={copy} newer={newer}");
                let tmp = tempfile::tempdir().unwrap();
                let file = local_file(tmp.path(), "a.png", &png_bytes(&gradient(12, 12)));
                let mut w = window_for(file, Arc::default());
                w.doc.pixelize([0, 0, 4, 4], 2).unwrap();
                let (tx, rx) = mpsc::channel();
                w.job = Some(Job {
                    kind: if copy {
                        JobKind::SaveCopy { close_after: false }
                    } else {
                        JobKind::Save { close_after: false }
                    },
                    rev: w.doc.rev(),
                    rx,
                });
                assert!(!super::super::Window::close_requested(&mut w), "{case}");
                assert!(w.close_when_done, "{case}");
                if newer {
                    w.doc.pixelize([4, 4, 8, 8], 2).unwrap();
                }
                let done = if copy {
                    JobDone::Copy("box:/a.edited.png".to_string(), Vec::new())
                } else {
                    JobDone::Saved(Saved::Written {
                        remote: "box:/a.png".to_string(),
                        backup: PathBuf::from("/backup/a.png"),
                        notes: Vec::new(),
                        not_kept: Vec::new(),
                    })
                };
                tx.send(Ok(done)).unwrap();
                w.poll_job(&egui::Context::default());
                assert_eq!(w.close_ok, !newer, "{case}");
                assert_eq!(w.prompt, newer, "{case}: asks");
                assert_eq!(w.doc.unsaved(), newer, "{case}");
            }
        }
    }

    #[test]
    fn save_refuses_a_changed_file_and_keeps_the_edit() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(30, 20));
        let mut file = local_file(tmp.path(), "a.png", &original);
        // Someone else writes the file after it was opened.
        std::fs::write(tmp.path().join("a.png"), b"someone else's bytes").unwrap();
        let mut doc = Doc::decode(file.original()).unwrap();
        doc.pixelize([0, 0, 8, 8], 4).unwrap();
        let encoded = doc.encode().unwrap().bytes;
        let Saved::Refused { message, kept } =
            file.save(|| Ok(Encoded::plain(encoded.clone()))).unwrap()
        else {
            panic!("expected Refused")
        };
        assert!(message.contains("changed since it was opened"), "{message}");
        assert!(message.contains(kept.to_str().unwrap()), "{message}");
        assert_eq!(std::fs::read(&kept).unwrap(), encoded);
        assert_eq!(
            std::fs::read(tmp.path().join("a.png")).unwrap(),
            b"someone else's bytes"
        );
        assert_eq!(kept.extension().unwrap(), "png");
    }

    #[test]
    fn save_without_posix_rename_is_refused_before_upload_and_save_copy_works() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(20, 20));
        let path = tmp.path().join("a.png");
        std::fs::write(&path, &original).unwrap();
        let abs = path.to_str().unwrap().to_string();
        let mut fs = NoReplace(LocalFs::new());
        let at = fs.stat(&abs).unwrap();
        let origin = Origin::new(Box::new(fs), None, None, abs, at);
        let mut file = ImageFile::new(origin, original.clone(), &tmp.path().join("cache"));
        assert!(!file.can_replace());
        let mut doc = Doc::decode(file.original()).unwrap();
        doc.pixelize([0, 0, 8, 8], 4).unwrap();
        let encoded = doc.encode().unwrap().bytes;
        let err = file
            .save(|| Ok(Encoded::plain(encoded.clone())))
            .unwrap_err()
            .to_string();
        assert!(err.contains("Save copy"), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), original, "untouched");
        assert!(
            walk(&crate::cache::backup_root(&tmp.path().join("cache"))).is_empty(),
            "no backup"
        );
        let copy = file.save_copy(&encoded).unwrap();
        assert!(copy.ends_with("/a.edited.png"), "{copy}");
    }

    /// Staging an edit and keeping a refused one never write over (or through) a file that
    /// already has the name: here, files planted under every name a second-precision stamp
    /// could give in the next three seconds.
    #[test]
    fn save_never_writes_over_an_existing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(30, 20));
        let mut file = local_file(tmp.path(), "a.png", &original);
        std::fs::write(tmp.path().join("a.png"), b"someone else's bytes").unwrap();
        let now = SystemTime::now();
        let mut planted = Vec::new();
        for k in 0..3 {
            let at = now + std::time::Duration::from_secs(k);
            let stamp = crate::cache::utc_stamp(at);
            let backup = crate::cache::backup_path(
                &file.cache_root,
                file.origin.host(),
                &file.origin.abs,
                at,
            );
            let names = ["edited", "conflict"]
                .map(|tag| file.edits.with_file_name(format!("a.{tag}-{stamp}.png")));
            for (n, path) in names.into_iter().chain([backup]).enumerate() {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                let body = format!("someone's file {n} at {k}");
                std::fs::write(&path, &body).unwrap();
                planted.push((path, body));
            }
        }
        let encoded = png_bytes(&gradient(6, 6));
        let Saved::Refused { kept, .. } =
            file.save(|| Ok(Encoded::plain(encoded.clone()))).unwrap()
        else {
            panic!("expected Refused")
        };
        for (path, body) in &planted {
            assert_eq!(&std::fs::read_to_string(path).unwrap(), body, "{path:?}");
        }
        assert_eq!(std::fs::read(&kept).unwrap(), encoded);
        // The backup took the next free name: the stamped one plus `-<random>`.
        let backups: Vec<PathBuf> = walk(&crate::cache::backup_root(&file.cache_root))
            .into_iter()
            .filter(|p| !planted.iter().any(|(q, _)| q == p))
            .collect();
        assert_eq!(backups.len(), 1, "{backups:?}");
        assert_eq!(std::fs::read(&backups[0]).unwrap(), original);
    }

    /// The backup, the staged edit and a kept (refused) edit are the owner's only: 0600 files in
    /// 0700 directories, whatever the umask lets through. What Save copy publishes is not: it
    /// gets the mode any new file in that directory gets.
    #[test]
    fn local_copies_of_an_image_are_owner_only() {
        if crate::testutil::rerun_under_umask_022(
            "gui::image::tests::local_copies_of_an_image_are_owner_only",
        ) {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(30, 20));
        let mut file = local_file(tmp.path(), "a.png", &original);
        std::fs::write(tmp.path().join("a.png"), b"someone else's bytes").unwrap();
        let Saved::Refused { kept, .. } = file
            .save(|| Ok(Encoded::plain(png_bytes(&gradient(6, 6)))))
            .unwrap()
        else {
            panic!("expected Refused")
        };
        let cache = tmp.path().join("cache");
        let backups = walk(&crate::cache::backup_root(&cache));
        assert_eq!(backups.len(), 1);
        for f in [&backups[0], &kept] {
            assert_eq!(mode(f), 0o600, "{f:?}");
        }
        for leaf in [backups[0].parent().unwrap(), kept.parent().unwrap()] {
            for dir in leaf.ancestors().take_while(|d| d.starts_with(&cache)) {
                assert_eq!(mode(dir), 0o700, "{dir:?}");
            }
        }
        let published = file.save_copy(&png_bytes(&gradient(6, 6))).unwrap();
        let control = tmp.path().join("control");
        std::fs::File::create(&control).unwrap();
        assert_eq!(mode(Path::new(&published)), mode(&control));
    }

    #[test]
    fn save_copy_writes_an_edited_sibling() {
        let tmp = tempfile::tempdir().unwrap();
        let original = png_bytes(&gradient(12, 12));
        let mut file = local_file(tmp.path(), "shot.png", &original);
        let encoded = png_bytes(&gradient(6, 6));
        let first = file.save_copy(&encoded).unwrap();
        assert!(first.ends_with("/shot.edited.png"), "{first}");
        let second = file.save_copy(&encoded).unwrap();
        assert!(second.ends_with("/shot.edited-1.png"), "{second}");
        assert_eq!(
            std::fs::read(tmp.path().join("shot.png")).unwrap(),
            original
        );
        assert_eq!(std::fs::read(&first).unwrap(), encoded);
    }

    /// Pasted text with no installed Hangul font is still drawn (egui's built-in font), and
    /// the status line says Hangul may not render; blank text is refused.
    #[test]
    fn pasted_text_without_a_hangul_font_says_hangul_may_not_render() {
        let mut doc = Doc::decode(&png_bytes(&gradient(80, 40))).unwrap();
        let before = doc.img.clone();
        let (line, area) = doc
            .paste_text(Some([0, 0, 80, 40]), "한글 ok", [0, 0, 0, 255], None)
            .unwrap();
        assert_eq!(
            line,
            "pasted text (5 chars) · no Hangul font found, so Hangul may not render"
        );
        assert_ne!(doc.img, before, "\"ok\" is drawn");
        assert_eq!(area[..2], [0, 0]);
        let err = doc
            .paste_text(Some([0, 0, 80, 40]), " \n\t", [0, 0, 0, 255], None)
            .unwrap_err();
        assert_eq!(err.to_string(), "the clipboard text is blank");
        assert!(
            doc.undo() && !doc.can_undo(),
            "one step: the blank paste made none"
        );
        assert_eq!(doc.img, before);
    }

    /// The window never asks for an empty rectangle: a drag that covers no whole pixel leaves
    /// none, and the model refuses one for every cut and paste.
    #[test]
    fn the_window_never_asks_for_an_empty_rectangle() {
        let bounds = Vec2::new(20.0, 10.0);
        let mut sel = Selection::default();
        for empty in [[3, 2, 0, 5], [3, 2, 5, 0]] {
            sel.set(empty);
            assert_eq!(sel.pixels(bounds), None, "{empty:?}");
            let mut doc = Doc::decode(&png_bytes(&gradient(20, 10))).unwrap();
            let picture = image::RgbaImage::new(2, 2);
            let black = [0, 0, 0, 255];
            assert!(doc.cut(Some(empty), black).is_err(), "{empty:?}");
            for fit in [clip::Fit::Stretch, clip::Fit::Fit, clip::Fit::OneToOne] {
                assert!(doc.paste_image(Some(empty), &picture, fit, black).is_err());
            }
            assert!(doc.paste_text(Some(empty), "x", black, None).is_err());
            assert!(!doc.can_undo(), "{empty:?}");
        }
    }

    #[test]
    fn state_hook_applies_ops_in_order() {
        let mut doc = Doc::decode(&png_bytes(&gradient(40, 40))).unwrap();
        let mut sel = Selection::default();
        let mut block = DEFAULT_BLOCK;
        let hooks = Hooks {
            state: super::super::State::parse("rect=10,10,21,15;op=pixelize,crop;block=4").unwrap(),
            ..Hooks::default()
        };
        apply_state(&mut doc, &mut sel, &mut block, &hooks).unwrap();
        assert_eq!(block, 4);
        assert_eq!(doc.size(), (21, 15));
        assert!(doc.can_undo());
        let mut bad = Doc::decode(&png_bytes(&gradient(4, 4))).unwrap();
        let hooks = Hooks {
            state: super::super::State::parse("op=crop").unwrap(),
            ..Hooks::default()
        };
        assert!(apply_state(&mut bad, &mut sel, &mut block, &hooks).is_err());
    }
}
