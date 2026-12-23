//! The cell core (10 §4): a screen on the grid is drawn into a ratatui-core [`Buffer`] — a
//! grapheme, a foreground and a background per cell, never a modifier (T37) — and the window
//! paints it here, each cell at (col × 8, row × 16) pt: its background, then its glyph at its own
//! cell in the skin's font. A glyph is never laid out with its neighbours, so a Hangul name stays
//! on the grid however wide the installed font draws it (T6, 10 §10). A wide glyph takes two
//! cells, and its second cell is painted in the glyph's colours, as a terminal paints it (10 §5).
//!
//! - The grid ([`Grid`]): the whole cells over a window area, and their rects in points.
//! - The painter ([`paint`]) and the layer record ([`set_recording`], [`layers`]): what each paint
//!   drew, kept for the pass when recording is on, for the test kit and the terminal; and, apart
//!   from it, what [`keep`] holds while a screen asks ([`kept`]).
//! - The regions ([`region`], [`regions`]): the cells a screen shows pixels in — a picture, a
//!   video's frame, a page (10 §3–§4) — kept with the layers, at their place among them, so the
//!   terminal lays a stand-in there (`term::compose`); a region's rect in points is where the
//!   window shows it (TP-4).
//! - The cell API ([`put`], [`put_right`], [`fill`], [`frame`], [`rule`], [`scroll_bar`]): colours
//!   as a [`Pen`] of the skin's opaque RGB (T15); widths as the buffer lays text out
//!   (unicode-width, by grapheme). For an ambiguous-wide terminal (10 §10) a text is measured,
//!   cut and put as its printer lays it ([`width_in`], [`fit_start_in`], [`fit_left_in`],
//!   [`put_in`], [`frame_in`]: a glyph of ambiguous width two cells, the blanks it takes in its
//!   own pen, a box line the printer takes for a frame's already its stand-in, F-wide-rest).
//! - The read-back ([`Layer::seen`], [`with_later`], [`row_text`], [`find`], [`colors`],
//!   [`runs`]): character, colours and caret per cell.
//! - [`index256`]: a skin colour in a 256-colour terminal (10 §5).
//! - [`set_ambiguous_wide`], [`ambiguous_wide`]: whether the passes are shown in a terminal that
//!   draws a glyph of ambiguous width in two cells (10 §10); [`pass_wide`]: whether the pass
//!   running on this thread is, for what is laid out without its context (F-wide-cut).
//!
//! A buffer is one layer, and a wide glyph half written over is erased (see [`put`]) inside it
//! only. A later layer whose cells cover half of a wide glyph in an earlier one leaves the glyph's
//! other half showing in the window, where a terminal erases the whole glyph: a screen that lays
//! one buffer over another (a dialog over the list) first [`fill`]s, in the lower buffer, the
//! cells the upper one covers.

use super::chrome::{self, CELL};
use super::term;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
pub use ratatui_core::buffer::Buffer;
use ratatui_core::buffer::{Cell, CellWidth};
pub use ratatui_core::layout::{Position, Rect as Cells};
pub use ratatui_core::style::Modifier;
use ratatui_core::style::{Color, Style};
use ratatui_core::text::Span;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

// ---------------------------------------------------------------------------------------------
// The grid.

/// A grid laid over a window area: its top-left corner and how many whole cells fit from there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub origin: Pos2,
    pub cols: u16,
    pub rows: u16,
}

impl Grid {
    /// The whole cells that fit in `area` from its top-left corner (rounded to a point); what is
    /// left at the right and the bottom, less than a cell, stays the area's background.
    pub fn over(area: Rect) -> Grid {
        let origin = area.min.round();
        // `as` saturates: an empty or upside-down area has no cells.
        let whole = |room: f32, cell: f32| (room / cell).floor().max(0.0) as u16;
        Grid {
            origin,
            cols: whole(area.max.x - origin.x, CELL.x),
            rows: whole(area.max.y - origin.y, CELL.y),
        }
    }

    /// All of it, in cells.
    pub fn all(&self) -> Cells {
        Cells::new(0, 0, self.cols, self.rows)
    }

    /// Cells `r` in points.
    pub fn rect(&self, r: Cells) -> Rect {
        rect_at(self.origin, r)
    }

    /// The cell under `p`, if it is on the grid.
    pub fn at(&self, p: Pos2) -> Option<Position> {
        let d = p - self.origin;
        let (x, y) = ((d.x / CELL.x).floor(), (d.y / CELL.y).floor());
        let inside = x >= 0.0 && y >= 0.0 && x < f32::from(self.cols) && y < f32::from(self.rows);
        inside.then(|| Position::new(x as u16, y as u16))
    }
}

/// `r` as two sides next to each other: the left one half its columns, rounded down, the right
/// one the rest — the odd column is the right side's.
pub fn halves(r: Cells) -> [Cells; 2] {
    parted(r, r.width / 2)
}

/// `r` as two panes next to each other: `left` of its columns, and the rest.
pub fn parted(r: Cells, left: u16) -> [Cells; 2] {
    let left = left.min(r.width);
    [
        Cells::new(r.x, r.y, left, r.height),
        Cells::new(r.x + left, r.y, r.width - left, r.height),
    ]
}

/// The rect in points of cells `r` on a grid whose cell (0, 0) is at `origin`.
fn rect_at(origin: Pos2, r: Cells) -> Rect {
    Rect::from_min_size(
        origin + Vec2::new(f32::from(r.x) * CELL.x, f32::from(r.y) * CELL.y),
        Vec2::new(f32::from(r.width) * CELL.x, f32::from(r.height) * CELL.y),
    )
}

// ---------------------------------------------------------------------------------------------
// Colours.

/// The two colours a cell is written in, opaque RGB (the skin's, T15). The cell API takes
/// nothing else, so a cell it writes never carries a modifier (T37).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pen {
    pub fg: Color32,
    pub bg: Color32,
}

impl Pen {
    pub const fn new(fg: Color32, bg: Color32) -> Pen {
        Pen { fg, bg }
    }

    fn style(self) -> Style {
        Style::new().fg(rgb(self.fg)).bg(rgb(self.bg))
    }
}

fn rgb(c: Color32) -> Color {
    debug_assert!(c.is_opaque(), "a cell's colour is opaque: {c:?}");
    Color::Rgb(c.r(), c.g(), c.b())
}

fn c32(c: Color) -> Option<Color32> {
    match c {
        Color::Rgb(r, g, b) => Some(Color32::from_rgb(r, g, b)),
        _ => None,
    }
}

/// The index a 256-colour terminal is sent for `c` (10 §5, T37): the nearest by RGB distance
/// among 16–255, xterm's 6×6×6 cube and its grey ramp, the lowest index of equals. 0–15 are never
/// sent: a terminal's theme repaints them.
pub fn index256(c: Color32) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let rgb = |i: u8| match i {
        16..=231 => {
            let n = usize::from(i - 16);
            [LEVELS[n / 36], LEVELS[n / 6 % 6], LEVELS[n % 6]]
        }
        _ => [8 + 10 * (i - 232); 3],
    };
    let distance = |i: u8| -> i32 {
        rgb(i)
            .into_iter()
            .zip([c.r(), c.g(), c.b()])
            .map(|(a, b)| (i32::from(a) - i32::from(b)).pow(2))
            .sum()
    };
    (16..=255).min_by_key(|&i| distance(i)).unwrap_or(16)
}

// ---------------------------------------------------------------------------------------------
// An ambiguous-wide terminal (10 §10, TS-6).

/// The context's passes are shown in a terminal that draws a glyph of ambiguous width in two
/// cells ([`set_ambiguous_wide`]).
#[derive(Debug, Clone, Copy, Default)]
struct AmbiguousWide;

fn ambiguous_wide_id() -> egui::Id {
    egui::Id::unique("sopen-ambiguous-wide")
}

/// Says that the passes of `ctx` are shown in a terminal that draws a glyph of ambiguous width
/// in two cells (`wide`), or not: the terminal backend says it once its probe has answered
/// (`term::Backend::enter`). A screen that knows a cell holds a glyph of sopen's own tables (the
/// hex view's CP437 column) substitutes 10 §10's stand-in at the source, where the printer could
/// not tell it from a name's letter.
pub fn set_ambiguous_wide(ctx: &egui::Context, wide: bool) {
    ctx.data_mut(|d| {
        if wide {
            d.insert_temp(ambiguous_wide_id(), AmbiguousWide);
        } else {
            d.remove_temp::<AmbiguousWide>(ambiguous_wide_id());
        }
    });
}

/// Whether `ctx`'s passes are shown in an ambiguous-wide terminal ([`set_ambiguous_wide`]); a
/// window's never are.
pub fn ambiguous_wide(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<AmbiguousWide>(ambiguous_wide_id()).is_some())
}

thread_local! {
    /// The last pass begun on this thread is shown in an ambiguous-wide terminal
    /// ([`begin_pass`]), and whether it is still running ([`end_pass`]).
    static PASS_WIDE: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// Says, as a pass of `ctx` begins on this thread, whether it is shown in an ambiguous-wide
/// terminal ([`ambiguous_wide`]), and that a pass runs: the shell's input plugin
/// (`gui::FKeyInput`, which `chrome::install` puts into every context sopen runs — the
/// terminal's, the window's, the test kit's) says it first, before its other hooks and the pass.
pub fn begin_pass(ctx: &egui::Context) {
    PASS_WIDE.with(|w| w.set((ambiguous_wide(ctx), true)));
}

/// Says that the pass running on this thread has ended: the shell's input plugin says it last,
/// after its other hooks (`gui::FKeyInput`). [`pass_wide`] keeps its value.
pub fn end_pass() {
    PASS_WIDE.with(|w| w.set((w.get().0, false)));
}

/// Whether the last pass begun on this thread is shown in an ambiguous-wide terminal
/// ([`begin_pass`]): what a box laid out without its context reads (`ops::dialog::layout`,
/// F-wide-cut), and a frame's title ([`frame`], F-wide-rest). False before any pass, and in every
/// window's pass, though a terminal's ran on the same thread before it (F12's switch runs the
/// window there). Outside a pass it is the last pass's, whatever context that was: no production
/// code lays a dialog out or draws a [`frame`] there — the one thing run outside a pass is the
/// window's logic-only tick (`eframe::App::logic` through `ctx.run_logic` while the window is
/// hidden; `Window::logic`: the switched window's and the address window's input), which lays
/// out no dialog, and a screen composed after its pass gives its hand-off boxes its own terminal
/// ([`frame_in`], `term::compose`) — and a debug build that is not a test says so on every
/// [`ops::dialog::layout`](crate::gui::browser::ops::dialog::layout).
pub fn pass_wide() -> bool {
    PASS_WIDE.with(|w| w.get().0)
}

/// Whether a pass is running on this thread ([`begin_pass`], [`end_pass`]).
pub fn in_pass() -> bool {
    PASS_WIDE.with(|w| w.get().1)
}

// ---------------------------------------------------------------------------------------------
// What reached the screen.

/// The context's last pass was not put on screen ([`set_presented`]): since the frame before
/// `since`, the context's count of frames when the first of them was said not to have been.
#[derive(Debug, Clone, Copy, Default)]
struct Unpresented {
    since: u64,
}

fn unpresented_id() -> egui::Id {
    egui::Id::unique("sopen-unpresented")
}

/// Says whether the pass just run in `ctx` reached the screen: the terminal backend does after
/// each pass, which it does not print while input is waiting (`term::Backend::serve`); a window
/// shows every pass and never says.
pub fn set_presented(ctx: &egui::Context, presented: bool) {
    let since = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        if presented {
            d.remove_temp::<Unpresented>(unpresented_id());
        } else if d.get_temp::<Unpresented>(unpresented_id()).is_none() {
            d.insert_temp(unpresented_id(), Unpresented { since });
        }
    });
}

/// Says that what the screen shows of `ctx` is none of its frames' (the terminal's switch, whose
/// passes ran on its dimmed screen before it says so): nothing counts as shown until a frame is
/// printed again, whatever [`set_presented`] said before (X4-quick fix-check).
pub fn set_unseen(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(unpresented_id(), Unpresented { since: 0 }));
}

/// Whether the pass before this one reached the screen ([`set_presented`]). A screen that acts
/// only on what was on screen keeps its paintings in an [`OnScreen`].
pub fn presented(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Unpresented>(unpresented_id()).is_none())
}

/// The number of the last frame of `ctx` that reached the screen, as a frame in its pass counts
/// itself (`cumulative_frame_nr`): the one before, else the one before those [`set_presented`]
/// said did not; none before the first.
fn last_printed(ctx: &egui::Context) -> Option<u64> {
    let unpresented = ctx.data(|d| d.get_temp::<Unpresented>(unpresented_id()));
    match unpresented {
        None => ctx.cumulative_frame_nr().checked_sub(1),
        Some(Unpresented { since }) => since.checked_sub(2),
    }
}

/// What is painted from now on in the pass of a context stands covered ([`set_covered`]).
#[derive(Debug, Clone, Copy, Default)]
struct Covered;

fn covered_id() -> egui::Id {
    egui::Id::unique("sopen-covered")
}

/// Says whether what is painted from now on in this pass of `ctx` stands under another dialog
/// that has the keyboard (F-git-covered): a screen that asks [`OnScreen::start`] while it does
/// records no painting, so a pass it stood covered in is never what the screen showed of it. The
/// git panel's draw says so before each of its parts, and `false` once it is done.
pub fn set_covered(ctx: &egui::Context, covered: bool) {
    ctx.data_mut(|d| {
        if covered {
            d.insert_temp(covered_id(), Covered);
        } else {
            d.remove_temp::<Covered>(covered_id());
        }
    });
}

/// Whether what is painted from now on in this pass of `ctx` stands covered ([`set_covered`]):
/// a dialog drawn then does not have the keyboard, and takes none for its field (F-git-covered).
pub fn covered(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Covered>(covered_id()).is_some())
}

/// A number of `ctx`'s own, the same in each of its frames and another in any other context: the
/// window's and the terminal's count their frames apart (a switch between them moves a screen
/// from one to the other).
fn context_mark(ctx: &egui::Context) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = egui::Id::unique("sopen-context-mark");
    ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// A frame of a context: its context's mark ([`context_mark`]) and its number.
type Frame = (u64, u64);

fn frame_of(ctx: &egui::Context) -> Frame {
    (context_mark(ctx), ctx.cumulative_frame_nr())
}

/// What a screen shows the owner (an action's dialog: what Run would run): the painting of the
/// last frame that reached the screen ([`presented`]), and that of the frame just run, until the
/// next frame knows whether it did. A Run or an Enter acts only on what [`OnScreen::start`] gives.
#[derive(Debug, Clone)]
pub struct OnScreen<T> {
    /// What shows and the frame it was painted in.
    shown: Option<(Frame, T)>,
    /// The last painting and the frame it was painted in.
    last: Option<(Frame, T)>,
    /// The frame [`OnScreen::start`] last answered in.
    asked: Option<Frame>,
    /// The pass stands covered as [`OnScreen::start`] was last asked ([`set_covered`]).
    covered: bool,
}

impl<T> Default for OnScreen<T> {
    fn default() -> Self {
        Self {
            shown: None,
            last: None,
            asked: None,
            covered: false,
        }
    }
}

impl<T> OnScreen<T> {
    /// At the start of a pass: what the screen shows now, the owner's view as they pressed this
    /// pass's keys — the painting of the last frame of this context that reached the screen (the
    /// one before, or the one before those that did not), if this screen painted in that frame;
    /// none if it did not: a new modal's unseen first layout, a frame the screen was not drawn in
    /// at all (a viewer over a dialog), another context's frame, which showed something else
    /// (X4-quick round 1). A second pass of a frame (egui's discarded one first) gets the
    /// frame's answer. Asked while the pass stands covered ([`set_covered`]), it answers the same,
    /// and what this pass paints is not recorded.
    pub fn start(&mut self, ctx: &egui::Context) -> Option<&T> {
        let now = frame_of(ctx);
        if self.asked != Some(now) {
            self.asked = Some(now);
            let printed = last_printed(ctx).map(|frame| (now.0, frame));
            let at = |p: &Option<(Frame, T)>| p.as_ref().map(|(frame, _)| *frame);
            let last = self.last.take();
            self.shown = match printed {
                Some(_) if at(&last) == printed => last,
                Some(_) if at(&self.shown) == printed => self.shown.take(),
                _ => None,
            };
        }
        // Asked on each pass, the last asking its own: a frame's last pass's painting is the
        // frame's, so a covered one drops what an earlier pass of the frame painted.
        self.covered = covered(ctx);
        if self.covered && self.last.as_ref().is_some_and(|(at, _)| *at == now) {
            self.last = None;
        }
        self.shown.as_ref().map(|(_, p)| p)
    }

    /// What this pass painted, after its [`OnScreen::start`]: a frame's last pass's is the frame's.
    /// Nothing while the pass stands covered ([`set_covered`]).
    pub fn painted(&mut self, painting: T) {
        if let (Some(at), false) = (self.asked, self.covered) {
            self.last = Some((at, painting));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Widths.

/// The graphemes of `span` as [`Buffer::set_stringn`] lays them out — those with a control
/// character or no width left out — each with the cells it takes.
fn graphemes<'a>(span: &'a Span<'a>) -> impl Iterator<Item = (&'a str, usize)> + 'a {
    span.styled_graphemes(Style::new())
        .map(|g| (g.symbol, usize::from(g.symbol.cell_width())))
        .filter(|&(_, w)| w > 0)
}

/// How many cells `text` takes when it is put into a buffer.
pub fn width(text: &str) -> usize {
    graphemes(&Span::raw(text))
        .map(|(_, w)| w)
        .inspect(|_| measured::add())
        .sum()
}

/// The graphemes [`width`] measured on this thread, whoever asked (a test's bound on a walk);
/// past the budget a test sets it panics, so a walk that would take minutes fails at once.
#[cfg(test)]
pub(crate) mod measured {
    use std::cell::Cell;

    thread_local! {
        static MEASURED: Cell<usize> = const { Cell::new(0) };
        static BUDGET: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// The graphemes measured since the last call.
    pub fn take() -> usize {
        MEASURED.with(|m| m.replace(0))
    }

    /// At most `most` until the guard it gives is dropped — on a panic inside the bounded call
    /// too, so no bound is left set on the thread.
    pub fn budget(most: usize) -> Budget {
        BUDGET.with(|b| b.set(Some(most)));
        Budget(())
    }

    /// A budget set ([`budget`]): dropped, there is none.
    #[must_use = "the budget ends when this is dropped"]
    pub struct Budget(());

    impl Drop for Budget {
        fn drop(&mut self) {
            BUDGET.with(|b| b.set(None));
        }
    }

    pub(super) fn add() {
        let now = MEASURED.with(|m| {
            m.set(m.get() + 1);
            m.get()
        });
        if let Some(most) = BUDGET.with(Cell::get) {
            assert!(now <= most, "over the budget of {most} graphemes measured");
        }
    }
}

/// [`width`]'s count outside the tests: none.
#[cfg(not(test))]
mod measured {
    #[inline(always)]
    pub(super) fn add() {}
}

/// The cells a symbol already in a buffer takes: ratatui-core's measure, without its debug
/// assertion on a control byte (a cell set directly may hold one).
fn cells_of(symbol: &str) -> u16 {
    if symbol.len() == 1 {
        1
    } else {
        symbol.cell_width()
    }
}

// ---------------------------------------------------------------------------------------------
// The painter.

/// One cell of a row as the window paints it and a terminal shows it: a wide glyph's second
/// cell has no symbol of its own and the glyph's colours, whatever the buffer holds there.
#[derive(Clone, Copy)]
struct Slot<'a> {
    x: u16,
    symbol: &'a str,
    /// The cells the symbol takes from here; 0 in a wide glyph's second cell.
    width: u16,
    fg: Option<Color32>,
    bg: Option<Color32>,
    modifier: Modifier,
}

fn slots(buf: &Buffer, y: u16) -> Vec<Slot<'_>> {
    let a = buf.area;
    let mut out = Vec::with_capacity(usize::from(a.width));
    let mut x = a.left();
    while x < a.right() {
        let cell = &buf[(x, y)];
        let width = cells_of(cell.symbol()).clamp(1, a.right() - x);
        let lead = Slot {
            x,
            symbol: cell.symbol(),
            width,
            fg: c32(cell.fg),
            bg: c32(cell.bg),
            modifier: cell.modifier,
        };
        out.push(lead);
        out.extend((1..width).map(|k| Slot {
            x: x + k,
            symbol: "",
            width: 0,
            ..lead
        }));
        x += width;
    }
    out
}

/// Paints `buf` with its cell (0, 0) at `origin`: per row one rectangle per run of a background,
/// then each glyph at its own cell's corner in the skin's font — a frame's glyph and `↔` in the
/// frames' ([`in_frame_font`]) — and the caret as the two scan lines at its cell's foot in the
/// cell's foreground. A wide glyph narrower than its cells (a Hangul syllable in most fonts) is
/// centred in them ([`laid_out`]). A glyph wider than the cells it takes (an emoji in a font that
/// draws it over two, 10 §10) is cut to them; only such a glyph gets a clip of its own, as each
/// clip is a draw call of its own and the rest of the screen stays one. A cell with no RGB
/// background is not painted (what is under it shows); a glyph with no RGB foreground is in the
/// skin's text colour. Recorded as a [`Layer`] when recording is on.
pub fn paint(painter: &egui::Painter, origin: Pos2, buf: &Buffer, caret: Option<Position>) {
    let a = buf.area;
    let (font, frames) = (chrome::font(), chrome::frame_font());
    let fg_of = |s: &Slot| s.fg.unwrap_or(chrome::PALETTE.text);
    for y in a.top()..a.bottom() {
        let row = slots(buf, y);
        let mut i = 0;
        while i < row.len() {
            let bg = row[i].bg;
            let e = i + row[i..].iter().take_while(|s| s.bg == bg).count();
            if let Some(fill) = bg {
                let run = Cells::new(row[i].x, y, (e - i) as u16, 1);
                painter.rect_filled(rect_at(origin, run), 0.0, fill);
            }
            i = e;
        }
        for s in row
            .iter()
            .filter(|s| s.width > 0 && !s.symbol.trim().is_empty())
        {
            let cells = rect_at(origin, Cells::new(s.x, y, s.width, 1));
            let font = if s.symbol.chars().any(in_frame_font) {
                &frames
            } else {
                &font
            };
            let galley = laid_out(painter, s.symbol, font, fg_of(s), s.width);
            if cells.contains_rect(Rect::from_min_size(cells.min, galley.size())) {
                painter.galley(cells.min, galley, fg_of(s));
            } else {
                painter
                    .with_clip_rect(cells)
                    .galley(cells.min, galley, fg_of(s));
            }
        }
    }
    if let Some(at) = caret.filter(|&p| a.contains(p)) {
        let cell = rect_at(origin, Cells::new(at.x, at.y, 1, 1));
        let foot = Rect::from_min_max(Pos2::new(cell.left(), cell.bottom() - 2.0), cell.max);
        let fg = slots(buf, at.y)
            .into_iter()
            .find(|s| s.x == at.x)
            .map_or(chrome::PALETTE.text, |s| fg_of(&s));
        painter.rect_filled(foot, 0.0, fg);
    }
    record(painter, origin, buf, caret);
}

/// `symbol` laid out alone in `font`, for `cells` cells from their corner: a glyph of two or more
/// cells narrower than them by two points or more is centred in them by whole points, laid out
/// after a leading space, so its galley still stands at the cells' corner (the read-back and the
/// test kit find it there) and inside them.
fn laid_out(
    painter: &egui::Painter,
    symbol: &str,
    font: &egui::FontId,
    color: Color32,
    cells: u16,
) -> Arc<egui::Galley> {
    let galley = painter.layout_no_wrap(symbol.to_string(), font.clone(), color);
    let room = f32::from(cells) * CELL.x - galley.size().x;
    if cells < 2 || room < 2.0 {
        return galley;
    }
    let mut job =
        egui::text::LayoutJob::simple(symbol.to_string(), font.clone(), color, f32::INFINITY);
    job.sections[0].leading_space = (room / 2.0).round();
    painter.layout_job(job)
}

// ---------------------------------------------------------------------------------------------
// The pass's record of what was painted in cells.

/// What one [`paint`] drew: where its cell (0, 0) is, the egui layer and the clip it was painted
/// under, the cells and the caret's cell. The record keeps the order of the calls; what is on top
/// on screen is by egui's order of `layer` (a modal's area over the central panel) first.
#[derive(Debug, Clone)]
pub struct Layer {
    pub origin: Pos2,
    pub layer: egui::LayerId,
    pub clip: Rect,
    pub buf: Buffer,
    pub caret: Option<Position>,
}

/// What a region shows (10 §3–§4): pixels, not cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A picture (in the window a texture painted once: X6-image).
    Picture,
    /// A video's frame (in the window a texture painted each pass: X6-media; in a terminal the
    /// frame on screen, drawn as a picture is: X7-video).
    Video,
    /// A page: in the window the web view kept at the region's rect (09 §2.2).
    Web,
}

/// What one [`region`] declared: where its grid's cell (0, 0) is, the egui layer and the clip it
/// was declared under, its cells and its kind, and its place in the order of the calls — after
/// the first `after` layers of the record; a picture's pixels when it carries them ([`picture`]),
/// or a video's frame ([`video`]).
#[derive(Debug, Clone)]
pub struct Region {
    pub origin: Pos2,
    pub layer: egui::LayerId,
    pub clip: Rect,
    pub cells: Cells,
    pub kind: Kind,
    pub after: usize,
    pub picture: Option<Picture>,
}

/// A picture's pixels as a region carries them to the terminal (10 §8, TP-kitty): shared, never
/// copied per pass, and a key that is the same for the same pixels — the file and its generation
/// — so the terminal sends a picture once and places it again on a scroll, a resize or a redraw
/// without sending it again.
#[derive(Clone)]
pub struct Picture {
    pub key: u64,
    pub pixels: Arc<image::RgbaImage>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (w, h) = self.pixels.dimensions();
        write!(f, "Picture({:#x}, {w}×{h})", self.key)
    }
}

#[derive(Clone, Default)]
struct Record {
    on: bool,
    layers: Vec<Arc<Layer>>,
    regions: Vec<Arc<Region>>,
}

fn record_id() -> egui::Id {
    egui::Id::unique("sopen-cell-layers")
}

/// Recording on (the test kit, the terminal) or off (the default: nothing is kept).
pub fn set_recording(ctx: &egui::Context, on: bool) {
    let record = Record {
        on,
        ..Record::default()
    };
    ctx.data_mut(|d| d.insert_temp(record_id(), record));
}

/// Forgets the layers and the regions recorded so far (before a pass).
pub fn clear(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        let r = d.get_temp_mut_or_default::<Record>(record_id());
        r.layers.clear();
        r.regions.clear();
    });
}

/// The layers painted since [`clear`], in the order [`paint`] was called.
pub fn layers(ctx: &egui::Context) -> Vec<Arc<Layer>> {
    ctx.data(|d| d.get_temp::<Record>(record_id()))
        .map(|r| r.layers)
        .unwrap_or_default()
}

/// Declares cells `cells`, on the grid whose cell (0, 0) is at `origin`, a region of `kind`
/// (10 §4): what the screen shows there is pixels, at the rect this returns — its cells × (8,
/// 16) pt. Recorded when recording is on, as the layers are, at its place among them: the
/// terminal lays its stand-in there ([`regions`], `term::compose`), so what is painted in cells
/// above it in egui's order covers it, as it covers cells. A screen that paints cells under its
/// region (a frame's fill) declares the region after that paint.
pub fn region(painter: &egui::Painter, origin: Pos2, cells: Cells, kind: Kind) -> Rect {
    declare(painter, origin, cells, kind, None)
}

/// [`region`] of a [`Kind::Picture`] that carries its pixels (TP-kitty): a terminal that draws
/// pictures draws them there, at the region's cells.
pub fn picture(painter: &egui::Painter, origin: Pos2, cells: Cells, picture: Picture) -> Rect {
    declare(painter, origin, cells, Kind::Picture, Some(picture))
}

/// [`region`] of a [`Kind::Video`] that carries the frame on screen (X7-video): a terminal that
/// draws pictures draws it there as it draws a picture, each new frame under a key of its own.
pub fn video(painter: &egui::Painter, origin: Pos2, cells: Cells, frame: Picture) -> Rect {
    declare(painter, origin, cells, Kind::Video, Some(frame))
}

fn declare(
    painter: &egui::Painter,
    origin: Pos2,
    cells: Cells,
    kind: Kind,
    picture: Option<Picture>,
) -> Rect {
    painter.ctx().data_mut(|d| {
        let r = d.get_temp_mut_or_default::<Record>(record_id());
        if r.on {
            let region = Region {
                origin,
                layer: painter.layer_id(),
                clip: painter.clip_rect(),
                cells,
                kind,
                after: r.layers.len(),
                picture,
            };
            r.regions.push(Arc::new(region));
        }
    });
    rect_at(origin, cells)
}

/// The regions declared since [`clear`], in the order [`region`] was called.
pub fn regions(ctx: &egui::Context) -> Vec<Arc<Region>> {
    ctx.data(|d| d.get_temp::<Record>(record_id()))
        .map(|r| r.regions)
        .unwrap_or_default()
}

/// What [`keep`] holds: apart from the record, so recording and [`clear`] are as they were.
#[derive(Clone, Default)]
struct Kept {
    on: bool,
    layers: Vec<Arc<Layer>>,
}

fn kept_id() -> egui::Id {
    egui::Id::unique("sopen-cell-kept")
}

/// Keeps each [`paint`] from now on, recording on or not (`on`), or stops (`off`); either way
/// what it kept before is forgotten. A screen painted before a dialog it did not know of is
/// drawn over it in the same pass can be blanked under that dialog from what it kept
/// (F-menu-own: the browser keeps the sides' paints while a git panel's menu is up, the panel
/// blanks them under the dialog a choice opens in its draw).
pub fn keep(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(kept_id(), Kept { on, layers: vec![] }));
}

/// The layers painted since [`keep`] was turned on, in the order [`paint`] was called.
pub fn kept(ctx: &egui::Context) -> Vec<Arc<Layer>> {
    ctx.data(|d| d.get_temp::<Kept>(kept_id()))
        .map(|k| k.layers)
        .unwrap_or_default()
}

fn record(painter: &egui::Painter, origin: Pos2, buf: &Buffer, caret: Option<Position>) {
    painter.ctx().data_mut(|d| {
        let recording = d.get_temp_mut_or_default::<Record>(record_id()).on;
        let keeping = d.get_temp_mut_or_default::<Kept>(kept_id()).on;
        if !(recording || keeping) {
            return;
        }
        let layer = Arc::new(Layer {
            origin,
            layer: painter.layer_id(),
            clip: painter.clip_rect(),
            buf: buf.clone(),
            caret,
        });
        if keeping {
            let k = d.get_temp_mut_or_default::<Kept>(kept_id());
            k.layers.push(layer.clone());
        }
        if recording {
            let r = d.get_temp_mut_or_default::<Record>(record_id());
            r.layers.push(layer);
        }
    });
}

// ---------------------------------------------------------------------------------------------
// The cell API: colour only, no modifiers (T37).

/// The colours of `pen` on `cell`, and no modifier.
fn ink(cell: &mut Cell, pen: Pen) {
    cell.fg = rgb(pen.fg);
    cell.bg = rgb(pen.bg);
    cell.modifier = Modifier::empty();
}

/// Cell (`x`, `y`) is about to be written: a wide glyph to its left that covers it becomes a
/// space in its colours, as a terminal erases a wide glyph half of which is overwritten (else
/// the glyph would still hide what is written here).
fn unsplit(buf: &mut Buffer, x: u16, y: u16) {
    for back in 1..=x.saturating_sub(buf.area.left()).min(3) {
        let cell = &mut buf[(x - back, y)];
        if cells_of(cell.symbol()) > back {
            cell.set_symbol(" ");
            return;
        }
    }
}

/// One cell's `symbol` (one cell wide) in `pen`, where the buffer has the cell.
fn set(buf: &mut Buffer, x: u16, y: u16, symbol: &str, pen: Pen) {
    if buf.area.contains(Position::new(x, y)) {
        unsplit(buf, x, y);
        let cell = &mut buf[(x, y)];
        cell.set_symbol(symbol);
        ink(cell, pen);
    }
}

/// `r` (as much of it as the buffer has) filled with spaces in `pen`.
pub fn fill(buf: &mut Buffer, r: Cells, pen: Pen) {
    let r = r.intersection(buf.area);
    for y in r.top()..r.bottom() {
        if r.width > 0 {
            unsplit(buf, r.left(), y);
        }
        for x in r.left()..r.right() {
            let cell = &mut buf[(x, y)];
            cell.reset();
            ink(cell, pen);
        }
    }
}

/// `text` from cell (`x`, `y`) in at most `max` cells and never half a wide glyph; the cells it
/// took. A wide glyph's second cell gets the glyph's colours: ratatui-core resets it, and the
/// window paints it, where a terminal paints the glyph's background across both (10 §4).
pub fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, max: usize, pen: Pen) -> usize {
    if !buf.area.contains(Position::new(x, y)) {
        return 0;
    }
    let (end, _) = buf.set_stringn(x, y, text, max, pen.style());
    if end > x {
        unsplit(buf, x, y);
    }
    for cx in x..end {
        ink(&mut buf[(cx, y)], pen);
    }
    usize::from(end - x)
}

/// `text` ending at cell `end` (exclusive), right-aligned; the cells it took. A text wider than
/// the room before `end` shows its start from cell 0.
pub fn put_right(buf: &mut Buffer, end: u16, y: u16, text: &str, pen: Pen) -> usize {
    let w = width(text).min(usize::from(end)) as u16;
    put(buf, end - w, y, text, usize::from(w), pen)
}

/// `text` as it fits in `room` cells: whole, or its longest start before "…" — a wide glyph that
/// does not fit ends it a cell earlier, never split (01 §3a).
pub fn fit_start(text: &str, room: usize) -> String {
    if width(text) <= room {
        return text.to_string();
    }
    if room == 0 {
        return String::new();
    }
    let span = Span::raw(text);
    let mut out = String::new();
    let mut used = 1;
    for (g, w) in graphemes(&span) {
        if used + w > room {
            break;
        }
        out.push_str(g);
        used += w;
    }
    out.push('…');
    out
}

/// `text` as it fits in `room` cells: whole, or its longest end after "…" — a path keeps the
/// folder it ends in.
pub fn fit_left(text: &str, room: usize) -> String {
    if width(text) <= room {
        return text.to_string();
    }
    if room == 0 {
        return String::new();
    }
    let span = Span::raw(text);
    let all: Vec<(&str, usize)> = graphemes(&span).collect();
    let mut used = 1;
    let mut kept = 0;
    for &(_, w) in all.iter().rev() {
        if used + w > room {
            break;
        }
        used += w;
        kept += 1;
    }
    std::iter::once("…")
        .chain(all[all.len() - kept..].iter().map(|&(g, _)| g))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Widths as an ambiguous-wide terminal lays a text (10 §10; F-wide-cut, F-wide-rest).

/// The cells `text` takes on the screen it is laid out for: as the grid has it ([`width`]), or —
/// `wide`, an ambiguous-wide terminal — as that terminal lays it, a glyph of ambiguous width in
/// two cells but the cut's `…` (`term::laid_cells`).
pub fn width_in(text: &str, wide: bool) -> usize {
    if !wide {
        return width(text);
    }
    (text.graphemes(true))
        .map(|g| term::laid_cells(g, width(g)))
        .sum()
}

/// `text` as it fits in `room` cells as [`width_in`] measures them, `wide` or not: whole, or its
/// longest start before "…" ([`fit_start`], a name's cut).
pub fn fit_start_in(text: &str, room: usize, wide: bool) -> String {
    if !wide {
        return fit_start(text, room);
    }
    if width_in(text, true) <= room {
        return text.to_string();
    }
    if room == 0 {
        return String::new();
    }
    let mut used = 1;
    let mut out: String = (text.graphemes(true))
        .take_while(|g| {
            used += width_in(g, true);
            used <= room
        })
        .collect();
    out.push('…');
    out
}

/// `text` as it fits in `room` cells as [`width_in`] measures them, `wide` or not: whole, or its
/// longest end after "…" ([`fit_left`], a title's cut).
pub fn fit_left_in(text: &str, room: usize, wide: bool) -> String {
    if !wide || width_in(text, true) <= room {
        return match wide {
            false => fit_left(text, room),
            true => text.to_string(),
        };
    }
    if room == 0 {
        return String::new();
    }
    let all: Vec<&str> = text.graphemes(true).collect();
    let mut used = 1;
    let kept = (all.iter().rev())
        .take_while(|g| {
            used += width_in(g, true);
            used <= room
        })
        .count();
    std::iter::once("…")
        .chain(all[all.len() - kept..].iter().copied())
        .collect()
}

/// `text` as the screen it is laid out for shows it: as written, or — `wide`, an ambiguous-wide
/// terminal — each box line or block in it that the printer takes for sopen's own frame already
/// the stand-in it sends there (`term::stand_ins`), so none ends the run early and the letters
/// before it reach the blanks after it.
pub fn shown_in(text: &str, wide: bool) -> std::borrow::Cow<'_, str> {
    match wide {
        true => term::stand_ins(text),
        false => std::borrow::Cow::Borrowed(text),
    }
}

/// `text` from cell (`x`, `y`) in at most `max` cells as [`put`] puts it, on the screen it is laid
/// out for (`wide`: an ambiguous-wide terminal, F-wide-rest). Wide, as that terminal's printer
/// lays it (`term::for_ambiguous_wide`): its box lines that printer takes for a frame's their
/// stand-ins ([`shown_in`]); no more of it than fits in `max` cells as laid there ([`width_in`]),
/// a glyph that does not fit ending it — the caller cuts it with "…" first where it wants one;
/// and the cells its letters take there filled in `pen` after it, one run with it, which the
/// printer moves them into — so nothing is cut there, whatever is around it. The cells it takes as
/// laid there. Not `wide`, [`put`] exactly.
pub fn put_in(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    text: &str,
    max: usize,
    pen: Pen,
    wide: bool,
) -> usize {
    if !wide {
        return put(buf, x, y, text, max, pen);
    }
    let text = shown_in(text, true);
    let mut used = 0;
    let mut end = 0;
    for (at, g) in text.grapheme_indices(true) {
        let w = width_in(g, true);
        if used + w > max {
            break;
        }
        (used, end) = (used + w, at + g.len());
    }
    let laid = u16::try_from(used).unwrap_or(u16::MAX);
    fill(buf, Cells::new(x, y, laid, 1), pen);
    put(buf, x, y, &text[..end], max, pen);
    used
}

/// One glyph `glyph` from cell (`x`, `y`) in `pen`, taking `cells` cells: [`put`]'s; or — a letter
/// of ambiguous width an ambiguous-wide terminal lays in two cells, `cells` two where the grid has
/// it in one — with its second cell marked as a printed wide glyph's is, no symbol, in `pen`:
/// that terminal's printer lays the letter over both and moves nothing (`term::glyphs`,
/// F-wide-rest). The cells it takes.
pub fn put_laid(buf: &mut Buffer, x: u16, y: u16, glyph: &str, cells: usize, pen: Pen) -> usize {
    let w = put(buf, x, y, glyph, cells, pen);
    if w == 1 && cells == 2 {
        set(buf, x + 1, y, "", pen);
        return cells;
    }
    w
}

/// A window's frame in `r`: filled with the body colour, its border a double line (`active`) or a
/// single one, `title` centred in the top border with a blank cell either side — cut to the
/// width less six cells, as `chrome::frame_title` cuts it. Returns the cells inside the border.
/// In an ambiguous-wide terminal — the pass's (`pass_wide`): a frame is drawn inside one — as
/// [`frame_in`] lays it there.
pub fn frame(buf: &mut Buffer, r: Cells, title: &str, active: bool) -> Cells {
    frame_in(buf, r, title, active, pass_wide())
}

/// [`frame`] on the screen it is laid out for: `wide`, an ambiguous-wide terminal, its title is
/// cut and centred by the cells that terminal lays it in ([`fit_left_in`], [`width_in`]) and put
/// so ([`put_in`]): the blanks its letters take are the title's own, before the line that ends
/// its run (F-wide-rest). Not `wide`, as ever.
pub fn frame_in(buf: &mut Buffer, r: Cells, title: &str, active: bool, wide: bool) -> Cells {
    let p = chrome::PALETTE;
    fill(buf, r, Pen::new(p.text, p.back));
    if r.width < 2 || r.height < 2 {
        return Cells::new(r.x, r.y, 0, 0);
    }
    let pen = line_pen(active);
    let [tl, tr, bl, br, h, v] = if active {
        ["╔", "╗", "╚", "╝", "═", "║"]
    } else {
        ["┌", "┐", "└", "┘", "─", "│"]
    };
    let (l, rt, t, b) = (r.left(), r.right() - 1, r.top(), r.bottom() - 1);
    for x in l + 1..rt {
        set(buf, x, t, h, pen);
        set(buf, x, b, h, pen);
    }
    for y in t + 1..b {
        set(buf, l, y, v, pen);
        set(buf, rt, y, v, pen);
    }
    for (x, y, corner) in [(l, t, tl), (rt, t, tr), (l, b, bl), (rt, b, br)] {
        set(buf, x, y, corner, pen);
    }
    let title = shown_in(title, wide);
    let shown = fit_left_in(&title, usize::from(r.width).saturating_sub(6), wide);
    if !shown.is_empty() {
        let w = width_in(&shown, wide) as u16;
        let x = l + (r.width - w) / 2;
        fill(buf, Cells::new(x - 1, t, w + 2, 1), pen);
        put_in(buf, x, t, &shown, w.into(), pen, wide);
    }
    Cells::new(l + 1, t + 1, r.width - 2, r.height - 2)
}

/// The frame's line colour on the body: white when `active`, light grey otherwise.
fn line_pen(active: bool) -> Pen {
    let p = chrome::PALETTE;
    let line = if active { p.frame_active } else { p.frame_idle };
    Pen::new(line.color, p.back)
}

/// The rule across a frame `r` at row `y`, joined to its sides: `╟─╢` (`active`) or `├─┤`.
pub fn rule(buf: &mut Buffer, r: Cells, y: u16, active: bool) {
    if r.width < 2 {
        return;
    }
    let pen = line_pen(active);
    let (l, rt) = (r.left(), r.right() - 1);
    for x in l + 1..rt {
        set(buf, x, y, "─", pen);
    }
    let (jl, jr) = if active {
        ("╟", "╢")
    } else {
        ("├", "┤")
    };
    set(buf, l, y, jl, pen);
    set(buf, rt, y, jr, pen);
}

/// The scroll bar in column `x` from row `top` for `rows` rows: ↑, the ░ track, ↓, and the red
/// thumb one cell tall where `at` (0 the top … 1 the end) puts it — at the top when there is
/// nothing to scroll (`None`), and nowhere when no track cell fits between the arrows.
pub fn scroll_bar(buf: &mut Buffer, x: u16, top: u16, rows: u16, at: Option<f32>) {
    let p = chrome::PALETTE;
    let pen = Pen::new(p.track, p.track_back);
    fill(buf, Cells::new(x, top, 1, rows), pen);
    if rows < 2 {
        return;
    }
    let bottom = top.saturating_add(rows - 1);
    set(buf, x, top, "↑", pen);
    for y in top + 1..bottom {
        set(buf, x, y, "░", pen);
    }
    set(buf, x, bottom, "↓", pen);
    if rows < 3 {
        return;
    }
    let y = top + thumb_row(rows, at);
    fill(buf, Cells::new(x, y, 1, 1), Pen::new(p.track, p.thumb));
}

/// The row of a [`scroll_bar`] of `rows` rows (three at least) its thumb is on, 0 the ↑'s.
pub fn thumb_row(rows: u16, at: Option<f32>) -> u16 {
    let room = f32::from(rows.max(3) - 3);
    1 + (room * at.unwrap_or(0.0).clamp(0.0, 1.0)).round() as u16
}

/// Whether the cell of `buf` at `at`, one of a frame's border, is a [`scroll_bar`]'s: the frame's
/// own cells are on the body's colour, its bar's on the track's or the thumb's.
pub fn on_scroll_bar(buf: &Buffer, at: Position) -> bool {
    let p = chrome::PALETTE;
    [rgb(p.track_back), rgb(p.thumb)].contains(&buf[at].bg)
}

// ---------------------------------------------------------------------------------------------
// Reading cells back (the test kit's cell queries, the parity oracle).

/// What one cell shows, as both backends must show it (10 §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The cell's grapheme; empty in a wide glyph's second cell.
    pub symbol: String,
    /// `None` where the buffer holds no RGB colour: no background is painted there, and its
    /// glyph is in the skin's text colour.
    pub fg: Option<Color32>,
    pub bg: Option<Color32>,
    pub caret: bool,
    /// Always empty from the cell API (T37); the oracle checks it.
    pub modifier: Modifier,
}

impl Layer {
    /// Cells `r` in points.
    pub fn rect(&self, r: Cells) -> Rect {
        rect_at(self.origin, r)
    }

    /// Every cell of the buffer's area, a row at a time from the top.
    pub fn seen(&self) -> Vec<Vec<Seen>> {
        let a = self.buf.area;
        (a.top()..a.bottom())
            .map(|y| {
                slots(&self.buf, y)
                    .into_iter()
                    .map(|s| Seen {
                        symbol: s.symbol.to_string(),
                        fg: s.fg,
                        bg: s.bg,
                        caret: self.caret == Some(Position::new(s.x, y)),
                        modifier: s.modifier,
                    })
                    .collect()
            })
            .collect()
    }
}

/// Layer `at` of `layers` (one pass's, [`layers`]) as the pass left it: each later layer on its
/// egui layer at its origin — the cells a screen blanked under a dialog drawn after it was
/// painted — laid over it inside its area, one cell at a time, where that one has a colour of its
/// own and its centre is inside that layer's clip. A glyph the clip cuts, or one a later cell
/// overwrites half of, is not erased as `term::compose` erases it.
pub fn with_later(layers: &[Arc<Layer>], at: usize) -> Layer {
    let mut out = (*layers[at]).clone();
    let area = out.buf.area;
    for l in &layers[at + 1..] {
        if l.layer != out.layer || l.origin != out.origin {
            continue;
        }
        let r = l.buf.area.intersection(area);
        for y in r.top()..r.bottom() {
            for x in r.left()..r.right() {
                let shows = l.clip.contains(l.rect(Cells::new(x, y, 1, 1)).center());
                if shows && c32(l.buf[(x, y)].bg).is_some() {
                    out.buf[(x, y)] = l.buf[(x, y)].clone();
                }
            }
        }
    }
    out
}

/// Row `y` of `buf` as text, with the cell each character is in (a wide glyph's second cell
/// adds nothing).
pub fn row_text(buf: &Buffer, y: u16) -> (String, Vec<u16>) {
    let (mut s, mut at) = (String::new(), Vec::new());
    for slot in slots(buf, y).into_iter().filter(|s| s.width > 0) {
        s.push_str(slot.symbol);
        at.extend(slot.symbol.chars().map(|_| slot.x));
    }
    (s, at)
}

/// Where a text stands in cells: the layer (its index in painting order) and the cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub layer: usize,
    pub cells: Cells,
}

/// Every place `text` stands within one row of a layer, in painting order.
pub fn find(layers: &[Arc<Layer>], text: &str) -> Vec<Hit> {
    let mut out = vec![];
    if text.is_empty() {
        return out;
    }
    let n = text.chars().count();
    for (layer, l) in layers.iter().enumerate() {
        let a = l.buf.area;
        for y in a.top()..a.bottom() {
            let (s, at) = row_text(&l.buf, y);
            for (start, _) in s.match_indices(text) {
                let ci = s[..start].chars().count();
                let (first, last) = (at[ci], at[ci + n - 1]);
                let end = last + cells_of(l.buf[(last, y)].symbol()).clamp(1, a.right() - last);
                out.push(Hit {
                    layer,
                    cells: Cells::new(first, y, end - first, 1),
                });
            }
        }
    }
    out
}

/// The foreground colours of `cells` (one row) in `l` as the window paints them, consecutive
/// repeats merged, as a galley's sections are.
pub fn colors(l: &Layer, cells: Cells) -> Vec<Color32> {
    let mut out: Vec<Color32> = vec![];
    let row = slots(&l.buf, cells.y);
    for s in row
        .iter()
        .filter(|s| s.x >= cells.left() && s.x < cells.right())
    {
        let c = s.fg.unwrap_or(chrome::PALETTE.text);
        if out.last() != Some(&c) {
            out.push(c);
        }
    }
    out
}

/// A frame's or a scroll bar's glyph (box drawing, blocks and shades): never part of a text.
pub fn frame_glyph(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259F}')
}

/// Whether [`paint`] draws `c` in the frames' font (`chrome::frame_font`, the VGA font's, whose
/// glyphs keep to their cell): a [`frame_glyph`], whose lines join row to row, and `↔` — the git
/// panel's `main↔origin` (`chrome::git::BOTH`) — which JetBrains Mono draws 1.07 points into the
/// cell on each side (−80..680 of its 600-unit advance). Every other glyph is the skin's font's.
pub fn in_frame_font(c: char) -> bool {
    frame_glyph(c) || c == '↔'
}

/// Whether a cell showing `symbol` in `fg` on `bg` is a frame's or a scroll bar's, never part of
/// a text: a [`frame_glyph`], or an arrow in the scroll bar's colours ([`scroll_bar`]) — an arrow
/// elsewhere (a status row's "↑ ↓ choose") is text.
pub fn frame_cell(symbol: &str, fg: Option<Color32>, bg: Option<Color32>) -> bool {
    let p = chrome::PALETTE;
    let bar = (fg, bg) == (Some(p.track), Some(p.track_back));
    (symbol.chars()).any(|c| frame_glyph(c) || (bar && matches!(c, '↑' | '↓')))
}

/// A run of text in a row: its cells and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub cells: Cells,
    pub text: String,
}

/// Every run of text in `buf`: per row, the stretches of one pair of colours with no frame's cell
/// ([`frame_cell`]) and no two spaces in a row, blanks at either end cut, blank ones left out.
pub fn runs(buf: &Buffer) -> Vec<Run> {
    let blank = |s: &Slot| s.symbol.trim().is_empty();
    let framed = |s: &Slot| frame_cell(s.symbol, s.fg, s.bg);
    let mut out = vec![];
    let a = buf.area;
    for y in a.top()..a.bottom() {
        let row: Vec<Slot> = slots(buf, y).into_iter().filter(|s| s.width > 0).collect();
        let mut i = 0;
        while i < row.len() {
            let colours = (row[i].fg, row[i].bg);
            let mut e = i;
            while e < row.len()
                && (row[e].fg, row[e].bg) == colours
                && !framed(&row[e])
                && !(blank(&row[e]) && row.get(e + 1).is_some_and(blank))
            {
                e += 1;
            }
            let run = &row[i..e];
            let first = run.iter().position(|s| !blank(s));
            let last = run.iter().rposition(|s| !blank(s));
            if let (Some(f), Some(l)) = (first, last) {
                let (from, to) = (&run[f], &run[l]);
                out.push(Run {
                    cells: Cells::new(from.x, y, to.x + to.width - from.x, 1),
                    text: run[f..=l].iter().map(|s| s.symbol).collect(),
                });
            }
            i = e.max(i + 1);
        }
    }
    out
}

#[cfg(test)]
mod tests;
