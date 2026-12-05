//! Pictures in the terminal (10 §8; TP-kitty and X7-draw2, X7-pick's and X7-draw's cuts): which
//! protocol draws a picture region ([`pick`]); kitty's graphics protocol, in-band ([`Kitty`]);
//! iTerm2's inline images and sixel ([`inline`]); half blocks, in cells ([`blocks`]).
//!
//! - **The pick** at start ([`pick`]): the start's one round trip (`term::PROBE`, the device
//!   attributes last, whose answer ends it) asks kitty's graphics query (`a=q`), the cell's size
//!   (`CSI 16 t`), XTVERSION and iTerm2's `ReportCellSize` ([`answers_of`]); kitty's `OK` is
//!   kitty, then iTerm2's answers iTerm2's protocol, a multiplexer half blocks, DA1's `4` sixel,
//!   then `TERM_PROGRAM` / `TERM` ([`Env`]), else half blocks — the help names what was picked
//!   and why ([`Pick::line`]). `SOPEN_PICTURES` (the environment) or else `pictures` (the
//!   config), `kitty`, `iterm2`, `sixel`, `blocks` or `none`, overrides the pick ([`setting`]);
//!   any other value is an error before the terminal is taken. An answer is not proof of
//!   drawing (10 §8, T20): herdr (`HC_TERMINAL_ID` in its panes) parses kitty's frames whether or
//!   not it draws them, and its `TERM_PROGRAM` says ghostty — there the environment is not read,
//!   only the answers, and the help says when the variable was seen. With none every picture
//!   region is its hand-off box, as before. The temp-file fast path is a later unit (10 §17's
//!   X7-draw, its rest).
//! - **The cell's size** in pixels ([`cell_size`]): at start the terminal's answer to `CSI 16 t`,
//!   else the window size's pixel fields over its cells (`TIOCGWINSZ`) when they are not zero,
//!   else 8×16; after a resize the window size's first ([`resized_cell_size`]: a font size
//!   changed is a resize), else the start's answer, else 8×16. iTerm2's and half blocks' take
//!   `ReportCellSize`'s where `CSI 16 t` is not answered; sixel's is the smallest of all that
//!   were said ([`Answers::sixel_cell`]).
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
//!   ([`Kitty::leave`]): a switch, the end, a panic or a signal. iTerm2's and sixel's lifecycle is
//!   the same, their delete the cells printed over them ([`inline`]'s header); half blocks are
//!   cells and need none.
//! - **A video** (X7-video): its region carries the frame on screen (`cells::video`), each frame
//!   a key of its own, and is drawn as a picture is, under the same lifecycle — but never
//!   magnified here ([`fitted_as`]: the terminal stretches it, as the window draws its texture
//!   smoothly) and sent at zlib's fast level; its next frame on the same cells is placed before
//!   the last one is freed ([`Kitty::frame`]), so one image a region is alive between frames.
//!   The cell's size is in the terminal's context too ([`set_cell`]), whatever draws: a video
//!   decodes at its region's pixels.

use crate::config::Pictures;
use crate::gui::cells::{Cells, Kind, Picture};
use crate::gui::chrome;
use anyhow::{bail, Result};
use eframe::egui;
use image::imageops::FilterType;
use image::RgbaImage;
use std::io::Write;

pub(crate) mod blocks;
pub(crate) mod inline;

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

/// What the start's round trip answered of pictures (`term::PROBE`, [`answers_of`]), and the
/// cell the window size gives ([`of_winsize`], put in by the backend).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Answers {
    /// Kitty's graphics query was answered `OK` (`ESC _ G i=31;OK ESC \`).
    pub kitty: bool,
    /// The device attributes (DA1, `CSI ? class ; attributes c`) hold `4`: sixel.
    pub sixel: bool,
    /// iTerm2's `ReportCellSize` was answered: only its protocol's terminals know it.
    pub cell_report: bool,
    /// The terminal XTVERSION (`CSI > q`) named, where sopen knows the name.
    pub version: Option<Version>,
    /// The cell's size in pixels (width, height), as `CSI 16 t` answered it.
    pub cell: Option<(u16, u16)>,
    /// …as `ReportCellSize` answered it: its points times its scale.
    pub reported: Option<(u16, u16)>,
    /// …as the window size gives it (`TIOCGWINSZ`'s pixels over its cells).
    pub window: Option<(u16, u16)>,
}

impl Answers {
    /// Whether anything said the cell's size.
    fn sized(&self) -> bool {
        self.sixel_cell().is_some()
    }

    /// The cell's size a sixel is drawn at (10 §8): the smallest, each way, of what the terminal
    /// and the window size said — a sixel is drawn pixel for pixel, so a cell taken too large
    /// would spill it over the cells around its region (a window just opened answered `CSI 16 t`
    /// with its 1× cell, 8 × 16, while its window size already had the 2× one, 17 × 37
    /// [M: WezTerm 20240203, 2026-12-01]); too small leaves black under it, never a spill.
    pub fn sixel_cell(&self) -> Option<(u16, u16)> {
        [self.cell, self.reported, self.window]
            .into_iter()
            .flatten()
            .filter(|&(w, h)| w > 0 && h > 0)
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)))
    }
}

/// A terminal XTVERSION names that the pick knows (its answer's first word).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version {
    Iterm2,
    WezTerm,
    /// tmux answers for itself: what it says of the screen is its own (DA1's `4`).
    Tmux,
}

impl Version {
    /// The terminal XTVERSION's answer `text` names: `WezTerm 20240203-…`, `tmux 3.7b`,
    /// `iTerm2 3.5.0`.
    fn of(text: &str) -> Option<Version> {
        match text.split([' ', '(']).next() {
            Some("iTerm2") => Some(Version::Iterm2),
            Some("WezTerm") => Some(Version::WezTerm),
            Some("tmux") => Some(Version::Tmux),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Version::Iterm2 => "iTerm2",
            Version::WezTerm => "WezTerm",
            Version::Tmux => "tmux",
        }
    }
}

/// What the answers to `term::PROBE` in `got` say of pictures (keys typed meanwhile among them):
/// kitty's `OK` (an error it names is no `OK`); DA1's attributes, after its first number (the
/// class: a VT132's `4;6` is no sixel); XTVERSION's name (`DCS > | text ST`); `ReportCellSize`
/// (`OSC 1337 ; ReportCellSize = height ; width [; scale] ST` or BEL, in points); `CSI 6 ;
/// height ; width t`. A reply counts only when it is whole and valid, each field at its place
/// ([`numbers`]): one garbled, short or long says nothing, not part of what it would.
pub(crate) fn answers_of(got: &[u8]) -> Answers {
    let mut out = Answers::default();
    let query = format!("\x1b_Gi={QUERY_ID};");
    for body in bodies(got, query.as_bytes(), &[b"\x1b\\"]) {
        out.kitty |= body == b"OK";
    }
    for body in bodies(got, b"\x1bP>|", &[b"\x1b\\"]) {
        out.version = out.version.or(Version::of(&String::from_utf8_lossy(body)));
    }
    for body in bodies(got, b"\x1b]1337;ReportCellSize=", &[b"\x1b\\", b"\x07"]) {
        let Some(n) = numbers::<f64>(&String::from_utf8_lossy(body)) else {
            continue;
        };
        let (h, w, scale) = match n[..] {
            [h, w] => (h, w, 1.0),
            [h, w, scale] => (h, w, scale),
            _ => continue,
        };
        let px = |v: f64| (v * scale).round();
        let fine = |v: f64| v.is_finite() && v > 0.0;
        let room = |v: f64| (1.0..4096.0).contains(&px(v));
        if fine(h) && fine(w) && fine(scale) && room(h) && room(w) {
            out.cell_report = true;
            out.reported = Some((px(w) as u16, px(h) as u16));
        }
    }
    for (params, last) in csis(got) {
        match last {
            b'c' => {
                let attributes = params.strip_prefix('?').and_then(numbers::<u16>);
                if let Some([_class, attributes @ ..]) = attributes.as_deref() {
                    out.sixel |= attributes.contains(&4);
                }
            }
            b't' => {
                if let Some([6, h, w]) = numbers::<u16>(&params).as_deref() {
                    if *h > 0 && *w > 0 {
                        out.cell = Some((*w, *h));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The `;`-separated fields of `text`, each a number of its own — none if one is empty or not
/// one (a reply garbled, or cut where a field is missing).
fn numbers<T: std::str::FromStr>(text: &str) -> Option<Vec<T>> {
    text.split(';').map(|n| n.parse().ok()).collect()
}

/// The bodies of the strings in `got` that start with `start` and end with one of `ends`, in
/// order; an unended one is still coming.
fn bodies<'a>(got: &'a [u8], start: &[u8], ends: &[&[u8]]) -> Vec<&'a [u8]> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(at) = super::find(&got[from..], start) {
        let body = from + at + start.len();
        let end = (ends.iter())
            .filter_map(|e| super::find(&got[body..], e).map(|k| (k, e.len())))
            .min();
        let Some((k, len)) = end else {
            break;
        };
        out.push(&got[body..body + k]);
        from = body + k + len;
    }
    out
}

/// The control sequences (`CSI params final`) in `got`, each its parameter and intermediate
/// bytes and its final byte; an unended one is still coming.
pub(crate) fn csis(got: &[u8]) -> Vec<(String, u8)> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(start) = super::find(&got[at..], b"\x1b[") {
        let params = at + start + 2;
        let Some(end) = (params..got.len()).find(|&i| !(0x20..=0x3f).contains(&got[i])) else {
            break;
        };
        if (0x40..=0x7e).contains(&got[end]) {
            let body = String::from_utf8_lossy(&got[params..end]).into_owned();
            out.push((body, got[end]));
            at = end + 1;
        } else {
            at = params;
        }
    }
    out
}

/// What the pick reads of the environment (10 §8): `TERM`, `TERM_PROGRAM`, whether `TMUX` and
/// `HC_TERMINAL_ID` are set — read once, by the run ([`Env::of_process`]); a test's backend has
/// none, so where a test runs does not change what it picks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Env {
    pub term: Option<String>,
    pub term_program: Option<String>,
    pub tmux: bool,
    /// herdr's panes have `HC_TERMINAL_ID` (T20).
    pub herdr: bool,
}

impl Env {
    /// This process's.
    pub fn of_process() -> Env {
        let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
        Env {
            term: std::env::var("TERM").ok(),
            term_program: std::env::var("TERM_PROGRAM").ok(),
            tmux: set("TMUX"),
            herdr: set("HC_TERMINAL_ID"),
        }
    }
}

/// Why the pick took what it did, when the owner did not say (the help's words, [`Pick::line`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// Kitty's query answered `OK`.
    Kitty,
    /// `ReportCellSize` answered.
    CellReport,
    /// XTVERSION named a terminal of iTerm2's protocol.
    Version(Version),
    /// A multiplexer between sopen and the screen, and how it was seen.
    Multiplexer(&'static str),
    /// DA1 says `4`.
    Sixel,
    /// DA1 says `4`, but nothing said the cell's size.
    Unsized,
    /// The environment variable that said it, with its value.
    Environment(&'static str),
    /// None of the above.
    Nothing,
}

/// Where the protocol in force came from (the help says it, [`Pick::line`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    /// The start's answers or the environment ([`Why`]), and whether `HC_TERMINAL_ID` was set
    /// (herdr, T20), where only the answers count.
    Answer { why: Why, herdr: bool },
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
    /// The help's line (F1 in the terminal): `pictures: kitty (answered)`, `pictures: sixel
    /// (DA1 says 4)`, `pictures: blocks (no answer; HC_TERMINAL_ID is set)`.
    pub fn line(&self) -> String {
        let from = match self.from {
            From::Answer { why, herdr } => {
                let said = match why {
                    Why::Kitty => "answered".to_string(),
                    Why::CellReport => "ReportCellSize answered".to_string(),
                    Why::Version(v) => format!("XTVERSION says {}", v.name()),
                    Why::Multiplexer(seen) => format!("a multiplexer: {seen}"),
                    Why::Sixel => "DA1 says 4".to_string(),
                    Why::Unsized => "DA1 says 4, the cell's size unknown".to_string(),
                    Why::Environment(said) => said.to_string(),
                    Why::Nothing => "no answer".to_string(),
                };
                match herdr {
                    true => format!("{said}; HC_TERMINAL_ID is set"),
                    false => said,
                }
            }
            From::Variable => "SOPEN_PICTURES".to_string(),
            From::Config => "the config's pictures".to_string(),
        };
        format!("pictures: {} ({from})", self.pictures.word())
    }
}

/// The owner's setting, if any: `SOPEN_PICTURES` (`env`; empty is unset), else the config's
/// `pictures`. A value of `SOPEN_PICTURES` that is not one of `pictures`' words is an error (the
/// config's own is one when the file is read).
pub(crate) fn setting(env: Option<&str>, config: Option<Pictures>) -> Result<Option<Pick>> {
    let pictures = match env.filter(|v| !v.is_empty()) {
        Some(word) => match Pictures::of_word(word) {
            Some(pictures) => pictures,
            None => {
                bail!("SOPEN_PICTURES must be kitty, iterm2, sixel, blocks or none (got '{word}')")
            }
        },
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

/// The pick (10 §8, T20): the owner's `setting` when there is one; else the start's answers —
/// kitty's `OK`; then `ReportCellSize`, or XTVERSION naming iTerm2 or WezTerm (iTerm2's
/// protocol: whole colours, scaled by the terminal); then a multiplexer seen (XTVERSION's `tmux`,
/// `TMUX`, a `TERM` of `tmux…` or `screen…`) is half blocks — it answers DA1 for itself, `4`
/// though nothing may draw a sixel past it [M: tmux 3.7b, no terminal attached], and passes on
/// the `TERM_PROGRAM` it was started with; then DA1's `4`, sixel where the cell's size is known
/// ([`Answers::sixel_cell`]), else half blocks; then the environment, unless `HC_TERMINAL_ID` is
/// set (herdr's says ghostty: herdr is half blocks until its answers say more) — `TERM_PROGRAM`
/// `iTerm.app` or `WezTerm` iTerm2's, `TERM` `xterm-kitty` kitty's; else half blocks. An answer
/// is taken as any terminal's: herdr's `OK` proves it parses kitty's frames, not that it draws
/// them.
pub(crate) fn pick(answers: Answers, env: &Env, setting: Option<Pick>) -> Pick {
    if let Some(set) = setting {
        return set;
    }
    let (pictures, why) = picked(answers, env);
    Pick {
        pictures,
        from: From::Answer {
            why,
            herdr: env.herdr,
        },
    }
}

/// [`pick`] without the owner's setting.
fn picked(a: Answers, env: &Env) -> (Pictures, Why) {
    if a.kitty {
        return (Pictures::Kitty, Why::Kitty);
    }
    if a.cell_report {
        return (Pictures::Iterm2, Why::CellReport);
    }
    if let Some(v @ (Version::Iterm2 | Version::WezTerm)) = a.version {
        return (Pictures::Iterm2, Why::Version(v));
    }
    let term = env.term.as_deref().unwrap_or("");
    let multiplexer = match () {
        _ if a.version == Some(Version::Tmux) => Some("XTVERSION says tmux"),
        _ if env.tmux => Some("TMUX is set"),
        _ if term.starts_with("tmux") => Some("TERM=tmux*"),
        _ if term.starts_with("screen") => Some("TERM=screen*"),
        _ => None,
    };
    if let Some(seen) = multiplexer {
        return (Pictures::Blocks, Why::Multiplexer(seen));
    }
    if a.sixel {
        return match a.sized() {
            true => (Pictures::Sixel, Why::Sixel),
            false => (Pictures::Blocks, Why::Unsized),
        };
    }
    if !env.herdr {
        match (env.term_program.as_deref(), term) {
            (Some("iTerm.app"), _) => {
                return (Pictures::Iterm2, Why::Environment("TERM_PROGRAM=iTerm.app"))
            }
            (Some("WezTerm"), _) => {
                return (Pictures::Iterm2, Why::Environment("TERM_PROGRAM=WezTerm"))
            }
            (_, "xterm-kitty") => return (Pictures::Kitty, Why::Environment("TERM=xterm-kitty")),
            _ => {}
        }
    }
    (Pictures::Blocks, Why::Nothing)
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
pub(crate) fn of_winsize(winsize: Option<[u16; 4]>) -> Option<(u16, u16)> {
    match winsize {
        Some([cols, rows, x, y]) if cols > 0 && rows > 0 && x >= cols && y >= rows => {
            Some((x / cols, y / rows))
        }
        _ => None,
    }
}

/// The cell's size in pixels kept in a terminal's context ([`set_cell`]).
#[derive(Debug, Clone, Copy, Default)]
struct Cell((u16, u16));

fn cell_id() -> egui::Id {
    egui::Id::unique("sopen-term-cell")
}

/// Says that `ctx`'s passes are shown in a terminal whose cell is `cell` pixels, whatever draws
/// its pictures — the backend, as it takes the terminal and after a resize (the drawer's cell,
/// [`Drawer::set_cell`]) — or in none (`None`: it let the terminal go). A video decodes its
/// frames at its region's cells × this (X7-video), never at the window's size.
pub(crate) fn set_cell(ctx: &egui::Context, cell: Option<(u16, u16)>) {
    ctx.data_mut(|d| match cell {
        Some(cell) => {
            d.insert_temp(cell_id(), Cell(cell));
        }
        None => {
            d.remove_temp::<Cell>(cell_id());
        }
    });
}

/// The cell's size in pixels of the terminal `ctx`'s passes are shown in ([`set_cell`]); none
/// in a window.
pub(crate) fn cell_of(ctx: &egui::Context) -> Option<(u16, u16)> {
    ctx.data(|d| d.get_temp::<Cell>(cell_id()))
        .map(|Cell(cell)| cell)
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
    transmit_at(id, picture, flate2::Compression::default())
}

/// [`transmit`] at zlib's `level`: a video's frame goes at the fast level (X7-video) — it is
/// never magnified, and the default level took 18 ms of a frame's 33 against 5 for 640 × 360 of
/// ffmpeg's `mandelbrot`, 245 against 25 for one under noise (10 §8 "Video" [M]).
fn transmit_at(id: u32, picture: &RgbaImage, level: flate2::Compression) -> String {
    let (w, h) = picture.dimensions();
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), level);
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
    fit_into(picture, w, h, true)
}

/// `picture` as a region of `kind` sends it for `w` × `h` pixels: a picture [`fitted`]; a video's
/// frame (X7-video) fitted the same way but never magnified here — on a canvas of the region's
/// shape at the frame's own scale, which the terminal stretches over the cells by all of the fit,
/// as the window's texture is drawn smoothly — so a 640 × 360 frame in a 2170 × 1100 view goes
/// as 706 × 360, not as 2116 × 1080 magnified by 3 (48 ms a frame against 5, 10 §8 "Video"
/// [M]).
pub(crate) fn fitted_as(kind: Kind, picture: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    fit_into(picture, w, h, kind != Kind::Video)
}

/// [`fitted`], magnified by its whole factor (`magnify`) or not.
fn fit_into(picture: &RgbaImage, w: u32, h: u32, magnify: bool) -> RgbaImage {
    let back = chrome::PALETTE.picture_back;
    let back = image::Rgba([back.r(), back.g(), back.b(), 255]);
    let (pw, ph) = picture.dimensions();
    if pw == 0 || ph == 0 || w == 0 || h == 0 {
        return RgbaImage::from_pixel(w.max(1), h.max(1), back);
    }
    let fit = (f64::from(w) / f64::from(pw)).min(f64::from(h) / f64::from(ph));
    let scaled;
    let (canvas, shown) = if fit >= 1.0 {
        let k = match magnify {
            true => (fit.floor() as u32).max(1),
            false => 1,
        };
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
/// cells, whether all of them show — no cell layer above it, no dialog's box, no status line
/// over any of them — and its kind (a video's frame is sent as [`fitted_as`] says).
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    pub picture: Picture,
    pub at: Cells,
    pub whole: bool,
    pub kind: Kind,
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
    /// with no cells is nothing. A picture freed whose placement is at the very cells a whole
    /// region is placed at in this frame — a video's next frame, another key on the same cells
    /// (X7-video) — is freed after that placement instead: the new one is over its cells before
    /// the old one goes, so the terminal has no moment with neither, which would show the
    /// stand-in between two frames.
    pub fn frame(&mut self, shown: &[Shown]) -> (String, String) {
        let shown: Vec<&Shown> = shown.iter().filter(|s| !s.at.is_empty()).collect();
        let declared: Vec<AtSize> = (shown.iter())
            .map(|s| (s.picture.key, self.size_of(s.at)))
            .collect();
        // The placements this frame wants — a whole region's each — numbered among those of one
        // picture at one size.
        let mut wanted: Vec<(&Shown, AtSize, u32)> = vec![];
        for (s, &want) in shown.iter().zip(&declared) {
            if s.whole {
                let n = wanted.iter().filter(|(_, w, _)| *w == want).count();
                wanted.push((s, want, n as u32 + 1));
            }
        }
        let mut before = String::new();
        let mut replaced = String::new();
        let mut freed = vec![];
        let placed = self.placed.clone();
        self.sent.retain(|s| {
            let keep = declared.contains(&(s.key, s.size));
            if !keep {
                let under = (placed.iter())
                    .any(|p| p.id == s.id && wanted.iter().any(|(w, ..)| w.at == p.at));
                match under {
                    true => replaced.push_str(&free(s.id)),
                    false => before.push_str(&free(s.id)),
                }
                freed.push(s.id);
            }
            keep
        });
        self.placed.retain(|p| !freed.contains(&p.id));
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
                    let sent = fitted_as(s.kind, &s.picture.pixels, w, h);
                    after.push_str(&match s.kind {
                        Kind::Video => transmit_at(id, &sent, flate2::Compression::fast()),
                        _ => transmit(id, &sent),
                    });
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
        after.push_str(&replaced);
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

/// The protocol drawing a terminal's pictures over its cells: kitty's, or one that writes them
/// into the cells (iTerm2's, sixel). Half blocks are cells ([`blocks`]) and none is drawn at all.
#[derive(Debug)]
pub(crate) enum Drawer {
    Kitty(Kitty),
    Inline(inline::Inline),
}

impl Drawer {
    /// The drawer of `pictures` with cells of `cell` pixels; none where nothing is drawn over the
    /// cells.
    pub fn of(pictures: Pictures, cell: (u16, u16)) -> Option<Drawer> {
        match pictures {
            Pictures::Kitty => Some(Drawer::Kitty(Kitty::new(cell))),
            Pictures::Iterm2 => Some(Drawer::Inline(inline::Inline::new(
                inline::Protocol::Iterm2,
                cell,
            ))),
            Pictures::Sixel => Some(Drawer::Inline(inline::Inline::new(
                inline::Protocol::Sixel,
                cell,
            ))),
            Pictures::Blocks | Pictures::None => None,
        }
    }

    pub fn set_cell(&mut self, cell: (u16, u16)) {
        match self {
            Drawer::Kitty(k) => k.cell = cell,
            Drawer::Inline(i) => i.set_cell(cell),
        }
    }

    /// Leaving the terminal: every picture deleted ([`Kitty::leave`], [`inline::Inline::leave`]).
    pub fn leave(&mut self) -> String {
        match self {
            Drawer::Kitty(k) => k.leave(),
            Drawer::Inline(i) => i.leave(),
        }
    }
}

#[cfg(test)]
mod tests;
