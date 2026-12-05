//! iTerm2's inline images and sixel (10 §8, X7-draw2): two protocols that write a picture into
//! the cells it covers, as a glyph is written — so it has no delete of its own: the cells
//! printed over it are its delete, and a picture goes when they are (a sixel: [M XTerm 390,
//! `-ti vt340`, sopen's bytes replayed]; an iTerm2 image: 추정, no terminal of it run).
//!
//! - **iTerm2** ([`iterm2`]): `OSC 1337 ; File = inline=1 ; size ; width ; height ;
//!   preserveAspectRatio=0 ; doNotMoveCursor=1 : <base64 PNG> BEL` at the region's top-left cell
//!   — the picture fitted to the region's pixels as kitty's is ([`super::fitted`]: its aspect
//!   kept, a smaller one magnified by its whole factor by nearest neighbour), an RGB PNG
//!   (`image`'s encoder, in the tree), stretched by the terminal over `width` × `height` cells.
//!   `doNotMoveCursor` keeps the cursor where it was (WezTerm takes it [M: 20240203], iTerm2
//!   [추정: not run]; without it WezTerm moves the cursor to the picture's last row [M]).
//! - **Sixel** ([`sixel`]): the picture fitted to exactly the region's pixels ([`exact`]: a
//!   sixel is drawn pixel for pixel, never scaled by the terminal), its height cut to a whole
//!   number of sixel bands (6 pixels) so no band reaches the row below, through a fixed palette —
//!   the 256-colour table's 6 × 6 × 6 cube and 24 greys, the same colours T15 sends cells in
//!   ([`register`], equal to `cells::index256`) — run-length encoded, raster attributes 1:1;
//!   sopen's own encoder (about 100 lines; a crate — `icy_sixel`, `sixel-rs` (libsixel's C
//!   library) — would add a dependency and a licence for what one function does here).
//! - **The drawer** ([`Inline`]): a picture region drawn where it is whole and its cells are
//!   above the screen's last row (WezTerm leaves the cursor on a sixel's last row, and an iTerm2
//!   image's without `doNotMoveCursor` [M]; a terminal that moves it to the row below would
//!   scroll the screen from the last row [추정]); the cells under
//!   it are printed blank in the picture's black first ([`Inline::plan`]) — so a picture that
//!   leaves a margin, or one a terminal draws a band short, shows black, not its stand-in — and
//!   the picture after them, once: again only when it is new, moved, or a cell inside it was
//!   printed (an ambiguous-wide terminal's row printed whole), or after a whole reprint, which
//!   erases it. A picture no longer drawn where it was — gone, moved, covered by any cell of a
//!   layer, an egui dialog's box or a line — has its cells reprinted whatever they were
//!   ([`Inline::plan`]'s `gone`: the printer forgets them); one another picture is written over at
//!   the same cells — a video's next frame (X7-video) — is not: that picture is taken for its
//!   delete [추정: a picture written over all of another's cells replacing it there is how a
//!   sixel and an iTerm2 image are meant to behave; not measured on a terminal]. A video's frame
//!   goes to iTerm2 never magnified ([`super::fitted_as`]). Leaving the terminal
//!   erases the screen first ([`Inline::leave`]).

use super::{fitted, fitted_as, Shown};
use crate::gui::cells::Cells;
use image::imageops::FilterType;
use image::{ImageEncoder as _, RgbaImage};
use std::sync::Arc;

/// Which of the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    Iterm2,
    Sixel,
}

/// `picture` (the region's pixels, opaque) as iTerm2's inline image over cells `at` (its
/// `width` × `height`), the cursor kept.
pub(crate) fn iterm2(picture: &RgbaImage, at: Cells) -> String {
    let (w, h) = picture.dimensions();
    let rgb: Vec<u8> = (picture.pixels())
        .flat_map(|p| [p.0[0], p.0[1], p.0[2]])
        .collect();
    let mut png = vec![];
    // A write into memory does not fail.
    let _ = image::codecs::png::PngEncoder::new(&mut png).write_image(
        &rgb,
        w,
        h,
        image::ExtendedColorType::Rgb8,
    );
    format!(
        "\x1b]1337;File=inline=1;size={};width={};height={};preserveAspectRatio=0;\
         doNotMoveCursor=1:{}\x07",
        png.len(),
        at.width,
        at.height,
        super::super::base64(&png)
    )
}

/// `picture` fitted to exactly `w` × `h` pixels: [`fitted`]'s canvas, stretched by nearest
/// neighbour over the rest of the factor (less than 2) where it is smaller — sixel's terminal
/// draws it at its own size.
pub(crate) fn exact(picture: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let canvas = fitted(picture, w, h);
    match canvas.dimensions() == (w.max(1), h.max(1)) {
        true => canvas,
        false => image::imageops::resize(&canvas, w.max(1), h.max(1), FilterType::Nearest),
    }
}

/// The 256-colour table's levels of its 6 × 6 × 6 cube (`cells::index256`'s).
const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// The palette register of `(r, g, b)`: the nearest colour of the 256-colour table's cube and
/// greys, as `cells::index256` finds it (ties to the lower index), less 16 — 0 to 239.
pub(crate) fn register(r: u8, g: u8, b: u8) -> u8 {
    // The cube: each channel's nearest level on its own (ties to the lower).
    let level = |v: u8| match v {
        0..=47 => 0,
        48..=115 => 1,
        116..=155 => 2,
        156..=195 => 3,
        196..=235 => 4,
        _ => 5,
    };
    let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
    let (lr, lg, lb) = (level(r), level(g), level(b));
    let cube = d(r, LEVELS[lr]) + d(g, LEVELS[lg]) + d(b, LEVELS[lb]);
    let grey = |k: u8| {
        let v = 8 + 10 * k;
        d(r, v) + d(g, v) + d(b, v)
    };
    let k = (0..24u8).min_by_key(|&k| grey(k)).unwrap_or(0);
    match grey(k) < cube {
        true => 216 + k,
        false => (36 * lr + 6 * lg + lb) as u8,
    }
}

/// Register `i`'s colour.
pub(crate) fn colour_of(i: u8) -> [u8; 3] {
    match i {
        0..=215 => {
            let n = usize::from(i);
            [LEVELS[n / 36], LEVELS[n / 6 % 6], LEVELS[n % 6]]
        }
        _ => [8 + 10 * (i - 216); 3],
    }
}

/// `picture` (opaque) as a sixel image: `DCS 0 ; 1 ; 0 q`, raster attributes `"1;1;w;h` (square
/// pixels), each register it uses defined in RGB percent, then each band of 6 rows — per
/// register in it, its row of sixels run-length encoded (`!n`), `$` between them — `-` between
/// bands; `ST`. Every pixel is in exactly one register's row, so all are painted.
pub(crate) fn sixel(picture: &RgbaImage) -> String {
    let (w, h) = picture.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    let index: Vec<u8> = (picture.pixels())
        .map(|p| register(p.0[0], p.0[1], p.0[2]))
        .collect();
    let mut used = [false; 240];
    for &i in &index {
        used[usize::from(i)] = true;
    }
    let mut out = format!("\x1bP0;1;0q\"1;1;{w};{h}");
    let pct = |v: u8| (u32::from(v) * 100 + 127) / 255;
    for i in (0..240u8).filter(|&i| used[usize::from(i)]) {
        let [r, g, b] = colour_of(i);
        out.push_str(&format!("#{i};2;{};{};{}", pct(r), pct(g), pct(b)));
    }
    let mut bits = vec![0u8; 240 * wu];
    for band in (0..hu).step_by(6) {
        let mut present = [false; 240];
        for dy in 0..6.min(hu - band) {
            let row = &index[(band + dy) * wu..(band + dy + 1) * wu];
            for (x, &i) in row.iter().enumerate() {
                bits[usize::from(i) * wu + x] |= 1 << dy;
                present[usize::from(i)] = true;
            }
        }
        let mut first = true;
        for i in (0..240).filter(|&i| present[i]) {
            if !std::mem::replace(&mut first, false) {
                out.push('$');
            }
            out.push_str(&format!("#{i}"));
            let row = &mut bits[i * wu..(i + 1) * wu];
            runs(&mut out, row);
            row.fill(0);
        }
        if band + 6 < hu {
            out.push('-');
        }
    }
    out.push_str("\x1b\\");
    out
}

/// One register's sixels of a band, run-length encoded, its trailing empty ones left out.
fn runs(out: &mut String, row: &[u8]) {
    let end = row.iter().rposition(|&b| b != 0).map_or(0, |k| k + 1);
    let mut x = 0;
    while x < end {
        let b = row[x];
        let n = row[x..end].iter().take_while(|&&c| c == b).count();
        let c = char::from(63 + b);
        if n > 3 {
            out.push_str(&format!("!{n}{c}"));
        } else {
            (0..n).for_each(|_| out.push(c));
        }
        x += n;
    }
}

/// A picture drawn on screen: its key, its cells, its bytes (sent again as they are).
#[derive(Debug)]
struct Drawn {
    key: u64,
    at: Cells,
    bytes: Arc<String>,
}

/// One frame's plan ([`Inline::plan`]): the pictures it draws (indexes into its `shown`) and the
/// cells of those drawn before and not again where they were — reprinted whatever they hold.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub draw: Vec<usize>,
    pub gone: Vec<Cells>,
}

/// iTerm2's or sixel's pictures in one terminal (see the module's header).
#[derive(Debug)]
pub(crate) struct Inline {
    pub protocol: Protocol,
    /// The cell's size in pixels the pictures are encoded at.
    cell: (u16, u16),
    drawn: Vec<Drawn>,
}

impl Inline {
    pub fn new(protocol: Protocol, cell: (u16, u16)) -> Inline {
        Inline {
            protocol,
            cell,
            drawn: vec![],
        }
    }

    /// Another cell's size (a resize, which prints the screen whole): every picture is encoded
    /// again.
    pub fn set_cell(&mut self, cell: (u16, u16)) {
        if cell != self.cell {
            self.cell = cell;
            self.drawn.clear();
        }
    }

    /// What a frame of `shown` (every picture region of a screen of `rows` rows) draws: each
    /// region whole, with cells, above the last row; and the cells of every picture drawn and
    /// not drawn again at the same cells. One whose cells a picture is drawn at in this frame —
    /// itself, or another written over all of them: a video's next frame (X7-video) — is not
    /// gone: what is written there is taken for its delete (not measured on a terminal: the
    /// module's header), and printing its cells first would show them between two frames.
    pub fn plan(&self, shown: &[Shown], rows: u16) -> Plan {
        let draw: Vec<usize> = (shown.iter().enumerate())
            .filter(|(_, s)| s.whole && !s.at.is_empty() && s.at.bottom() < rows)
            .map(|(k, _)| k)
            .collect();
        let gone = (self.drawn.iter())
            .filter(|d| !(draw.iter()).any(|&k| shown[k].at == d.at))
            .map(|d| d.at)
            .collect();
        Plan { draw, gone }
    }

    /// The bytes after a frame's cells (`plan` of `shown`): each picture it draws at its
    /// top-left cell where it is new, moved, under a cell `printed` (`(x, y)` each) or after a
    /// whole reprint (`reprint`) — encoded once per picture and cells.
    pub fn send(
        &mut self,
        shown: &[Shown],
        plan: &Plan,
        printed: &[(u16, u16)],
        reprint: bool,
    ) -> String {
        let mut out = String::new();
        let mut drawn = vec![];
        for &k in &plan.draw {
            let s = &shown[k];
            let was = (self.drawn.iter()).find(|d| d.key == s.picture.key && d.at == s.at);
            let hit = (printed.iter()).any(|&(x, y)| {
                (s.at.left()..s.at.right()).contains(&x) && (s.at.top()..s.at.bottom()).contains(&y)
            });
            let bytes = match was {
                Some(d) => d.bytes.clone(),
                None => Arc::new(self.encode(s)),
            };
            if reprint || was.is_none() || hit {
                out.push_str(&format!("\x1b[{};{}H", s.at.y + 1, s.at.x + 1));
                out.push_str(&bytes);
            }
            drawn.push(Drawn {
                key: s.picture.key,
                at: s.at,
                bytes,
            });
        }
        self.drawn = drawn;
        out
    }

    /// `s`'s picture encoded for its cells.
    fn encode(&self, s: &Shown) -> String {
        let w = u32::from(s.at.width) * u32::from(self.cell.0);
        let h = u32::from(s.at.height) * u32::from(self.cell.1);
        match self.protocol {
            Protocol::Iterm2 => iterm2(&fitted_as(s.kind, &s.picture.pixels, w, h), s.at),
            Protocol::Sixel => {
                let bands = match h >= 6 {
                    true => h - h % 6,
                    false => h,
                };
                sixel(&exact(&s.picture.pixels, w, bands))
            }
        }
    }

    /// Before a whole reprint (its `CSI 2 J` erases every picture): none is on screen.
    pub fn forget(&mut self) {
        self.drawn.clear();
    }

    /// Leaving the terminal (a switch, the end, a panic, a signal): the screen erased where a
    /// picture is on it — the alternate screen's pictures go with it in a terminal that has one,
    /// and this is their delete in one that has not.
    pub fn leave(&mut self) -> String {
        match std::mem::take(&mut self.drawn).is_empty() {
            true => String::new(),
            false => "\x1b[0m\x1b[2J".to_string(),
        }
    }
}
