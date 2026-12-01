//! Half blocks (10 §8, X7-draw2), the floor every terminal can show: a picture region drawn as
//! cells of the screen's own — `▀`, its foreground the upper pixel and its background the lower,
//! two pixels a cell — laid where the region's stand-in would be (`term::compose`), so a layer
//! above it covers it as it covers any cells, and the receipt (`SOPEN_CELLS`) has them. Their
//! colours go out as every cell's do (T15: RGB, or the 256-colour table). The picture is fitted
//! to the region's cells with its aspect kept by the cell's pixel ratio (a half cell is
//! `cell.0` × `cell.1 / 2` pixels), centred on the picture's black — magnified by nearest
//! neighbour as the window's texture is, scaled down with a triangle filter. In an
//! ambiguous-wide terminal `▀` takes two cells (Unicode's East Asian Width A): a cell there is a
//! blank in the mean of its two pixels, one pixel a cell. Fitted once per picture, cells and
//! cell's size ([`cached`]) — the mean is taken from the kept pairs as the cells are laid — so a
//! pass that changes nothing scales nothing.

use crate::gui::cells::Picture;
use crate::gui::chrome;
use eframe::egui::{self, Color32};
use image::imageops::FilterType;
use image::RgbaImage;
use std::sync::Arc;

/// The glyph of a half-block cell.
pub(crate) const UPPER: &str = "▀";

/// Each cell of `cols` × `rows` (row by row) as half blocks of `picture` with cells of `cell`
/// pixels: its upper pixel and its lower one.
pub(crate) fn half_blocks(
    picture: &RgbaImage,
    (cols, rows): (u16, u16),
    cell: (u16, u16),
) -> Vec<[Color32; 2]> {
    let (w, h) = (u32::from(cols), 2 * u32::from(rows));
    let back = chrome::PALETTE.picture_back;
    let mut canvas = RgbaImage::from_pixel(
        w.max(1),
        h.max(1),
        image::Rgba([back.r(), back.g(), back.b(), 255]),
    );
    let (pw, ph) = picture.dimensions();
    // A half cell's pixels, each way.
    let (bw, bh) = (f64::from(cell.0.max(1)), f64::from(cell.1.max(1)) / 2.0);
    if pw > 0 && ph > 0 && w > 0 && h > 0 {
        let fit = (f64::from(w) * bw / f64::from(pw)).min(f64::from(h) * bh / f64::from(ph));
        let sw = ((f64::from(pw) * fit / bw).round() as u32).clamp(1, w);
        let sh = ((f64::from(ph) * fit / bh).round() as u32).clamp(1, h);
        let filter = match sw >= pw && sh >= ph {
            true => FilterType::Nearest,
            false => FilterType::Triangle,
        };
        let scaled = image::imageops::resize(picture, sw, sh, filter);
        let (x, y) = ((w - sw) / 2, (h - sh) / 2);
        image::imageops::overlay(&mut canvas, &scaled, i64::from(x), i64::from(y));
    }
    let px = |x: u32, y: u32| {
        let p = canvas.get_pixel(x, y).0;
        Color32::from_rgb(p[0], p[1], p[2])
    };
    (0..u32::from(rows))
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| [px(x, 2 * y), px(x, 2 * y + 1)])
        .collect()
}

/// One pixel a cell, for an ambiguous-wide terminal: the mean of a cell's two.
pub(crate) fn mean([a, b]: [Color32; 2]) -> Color32 {
    let m = |x: u8, y: u8| ((u16::from(x) + u16::from(y)).div_ceil(2)) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Half blocks are drawn in `ctx`'s terminal, its cell `cell` pixels ([`set`]).
#[derive(Debug, Clone, Copy, Default)]
struct On((u16, u16));

fn on_id() -> egui::Id {
    egui::Id::unique("sopen-half-blocks")
}

/// Says that the terminal `ctx`'s passes are shown in draws pictures as half blocks, its cell
/// `cell` pixels, or not (`None`): the backend says it once the pick is made, and again after a
/// resize.
pub(crate) fn set(ctx: &egui::Context, cell: Option<(u16, u16)>) {
    ctx.data_mut(|d| match cell {
        Some(cell) => {
            d.insert_temp(on_id(), On(cell));
        }
        None => {
            d.remove_temp::<On>(on_id());
        }
    });
}

/// The cell's size half blocks are drawn with in `ctx`'s terminal, if they are ([`set`]).
pub(crate) fn of(ctx: &egui::Context) -> Option<(u16, u16)> {
    ctx.data(|d| d.get_temp::<On>(on_id())).map(|On(cell)| cell)
}

/// What [`cached`] keeps: the last few pictures' cells, by picture, cells and cell's size.
type Key = (u64, (u16, u16), (u16, u16));

#[derive(Clone, Default)]
struct Kept(Vec<(Key, Arc<Vec<[Color32; 2]>>)>);

/// How many fitted pictures [`cached`] keeps (a preview and a view, and one each way).
const KEPT: usize = 4;

/// [`half_blocks`] of `picture` for `cells`, kept in `ctx` for the next pass.
pub(crate) fn cached(
    ctx: &egui::Context,
    picture: &Picture,
    cells: (u16, u16),
    cell: (u16, u16),
) -> Arc<Vec<[Color32; 2]>> {
    let id = egui::Id::unique("sopen-half-blocks-kept");
    let key = (picture.key, cells, cell);
    if let Some(found) = ctx.data(|d| {
        let kept = d.get_temp::<Kept>(id)?;
        kept.0.into_iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }) {
        return found;
    }
    let made = Arc::new(half_blocks(&picture.pixels, cells, cell));
    ctx.data_mut(|d| {
        let kept = d.get_temp_mut_or_default::<Kept>(id);
        kept.0.retain(|(k, _)| *k != key);
        kept.0.push((key, made.clone()));
        if kept.0.len() > KEPT {
            kept.0.remove(0);
        }
    });
    made
}
