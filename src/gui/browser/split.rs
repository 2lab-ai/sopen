//! The split (10 §4, M40-split): how many columns stand left of the line between two panes side by
//! side — the panels' two sides, or the editor's column and its text (12 §6.1) — and that line
//! dragged with the mouse.
//!
//! - **One owner** ([`Split`], the browser's): a share of the columns for each line, none until it
//!   is dragged — the grid's halves ([`cells::halves`]) and [`view::column_width`] then. A resize
//!   keeps the share. Whoever lays two panes asks [`Split::here`] and nothing else.
//! - **The line** is offered by the pass that drew the panes ([`offer`]): the right pane's left
//!   border over the panes' height, and the left pane's right border beside it where that pane's
//!   scroll bar does not stand. No pass, no line: a viewer, the wide git panel.
//! - **The drag** is read from the raw input before the pass ([`input_hook`], the shell's), as the
//!   mode button's press is: the press on the line and its release are taken there, so neither is a
//!   pane's — no row clicked, no keyboard moved — and a press, a move and a release in one pass are
//!   each read where they were (egui's hit test knows only where the pointer ended up). The terminal
//!   backend asks [`on_line`] before it takes a press for a hand-off box's.

use super::view;
use crate::gui::cells::{self, Grid, Position};
use crate::gui::chrome::CELL;
use crate::gui::help;
use eframe::egui::{self, Event, PointerButton, Pos2};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// The least columns of a side: a list's Name (4), Ext and Size columns, a blank between each,
/// inside its border (`list_cells`).
const SIDE: u16 = 27;

/// The least columns of the editor's column: its two tabs inside its border.
const COLUMN: u16 = 12;

/// Which line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Of {
    /// The one between the panels' two sides.
    Sides,
    /// The one between the editor's column and its text.
    Column,
}

impl Of {
    /// The least and the most columns left of the line on a grid `cols` wide; none where the
    /// grid has no room for the least of both panes: no share counts there and no line is offered.
    fn limits(self, cols: u16) -> Option<(u16, u16)> {
        let (least, most) = match self {
            Of::Sides => (SIDE, cols.saturating_sub(SIDE)),
            Of::Column => (COLUMN, cols / 2),
        };
        (least <= most).then_some((least, most))
    }
}

/// A line's place, as the drag left it: `left` columns of a grid `of` columns wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Share {
    left: u16,
    of: u16,
}

/// Where the lines stand: kept for the run by the browser, and carried by the switch's state
/// (10 §7.4). None: never dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct Split {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sides: Option<Share>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    column: Option<Share>,
}

impl Split {
    /// Neither line was dragged: the switch's state has nothing to say of them.
    pub(super) fn untouched(&self) -> bool {
        *self == Split::default()
    }

    /// A share the switch's line brought is one of a grid's columns ([`Share`]).
    pub(super) fn check(&self) -> Result<(), String> {
        for s in [self.sides, self.column].into_iter().flatten() {
            if s.of == 0 || s.left > s.of {
                return Err(format!(
                    "the switch's state has a split at {} of {} columns",
                    s.left, s.of
                ));
            }
        }
        Ok(())
    }

    /// The columns left of `of`'s line on `grid` in this pass: where the pointer holds it while it
    /// is dragged, which its share then is, within its limits; else the share's; else, never
    /// dragged or no room for a line, the grid's own.
    pub(super) fn here(&mut self, ctx: &egui::Context, of: Of, grid: &Grid) -> u16 {
        let cols = grid.cols;
        let share = match of {
            Of::Sides => &mut self.sides,
            Of::Column => &mut self.column,
        };
        let limits = of.limits(cols);
        let now = match (*share, limits) {
            (Some(s), Some((least, most))) => {
                let left = u32::from(s.left) * u32::from(cols) / u32::from(s.of.max(1));
                (left as u16).clamp(least, most)
            }
            _ => match of {
                Of::Sides => cells::halves(grid.all())[0].width,
                Of::Column => view::column_width(cols),
            },
        };
        // Only a move that asks for another column is a share: a press alone is none.
        match (dragged_to(ctx, of, grid), limits) {
            (Some(to), Some((least, most))) if to != i32::from(now) => {
                let left = to.clamp(least.into(), most.into()) as u16;
                *share = Some(Share { left, of: cols });
                left
            }
            _ => now,
        }
    }
}

/// The line as a pass offered it: column `left` of `grid` on the rows `rows`, and the column
/// before it on those that are not `bars`' — the left pane's scroll bar's.
#[derive(Debug, Clone)]
struct Line {
    of: Of,
    grid: Grid,
    layer: egui::LayerId,
    left: u16,
    rows: Range<u16>,
    bars: Vec<u16>,
}

impl Line {
    /// No dialog or menu is up over the panes: each is a modal, as the last pass left it.
    fn free(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.is_above_modal_layer(self.layer))
    }

    /// The pointer's column over `left`, 0 or -1, where `pos` is on the line and nothing stands
    /// over it there: a dialog's layer, and everywhere under a modal one, as egui's own hit test
    /// has it.
    fn hit(&self, ctx: &egui::Context, pos: Pos2) -> Option<i32> {
        let at = self.grid.at(pos)?;
        let on = self.rows.contains(&at.y)
            && (at.x == self.left || (at.x + 1 == self.left && !self.bars.contains(&at.y)));
        (on && ctx.layer_id_at(pos) == Some(self.layer))
            .then(|| i32::from(at.x) - i32::from(self.left))
    }
}

/// The line under the button: `grab`, the pointer's column over the line's as it was pressed;
/// `at`, where the pointer was last, in points; `to`, where this pass's moves took it; `held`,
/// until something ends the drag ([`input_hook`]).
#[derive(Debug, Clone, Copy)]
struct Drag {
    of: Of,
    grab: i32,
    at: f32,
    to: Option<f32>,
    held: bool,
}

impl Drag {
    /// The pointer is at `pos`: a move, unless it was there — so a button let go where it was
    /// pressed moves nothing, wherever a resize took the line meanwhile.
    fn went(&mut self, pos: Pos2) {
        if pos.x != self.at {
            (self.at, self.to) = (pos.x, Some(pos.x));
        }
    }
}

fn line_id() -> egui::Id {
    egui::Id::unique("sopen-split-line")
}

fn drag_id() -> egui::Id {
    egui::Id::unique("sopen-split-drag")
}

fn line(ctx: &egui::Context) -> Option<Line> {
    ctx.data(|d| d.get_temp::<Line>(line_id()))
}

fn drag(ctx: &egui::Context) -> Option<Drag> {
    ctx.data(|d| d.get_temp::<Drag>(drag_id()))
}

/// The columns left of `of`'s line where this pass's input dragged it to, off the grid too.
fn dragged_to(ctx: &egui::Context, of: Of, grid: &Grid) -> Option<i32> {
    let d = drag(ctx).filter(|d| d.of == of)?;
    Some(((d.to? - grid.origin.x) / CELL.x).floor() as i32 - d.grab)
}

/// Offers `of`'s line on `rows` of `grid`, `left` columns from its left edge, once the left pane
/// is painted and before anything else is, [`cells::keep`] on since before it: the rows of the
/// pane's right border that its scroll bar stands on are read off what it painted.
pub(super) fn offer(ui: &egui::Ui, of: Of, grid: &Grid, rows: Range<u16>, left: u16) {
    if of.limits(grid.cols).is_none() {
        return;
    }
    let ctx = ui.ctx();
    let kept = cells::kept(ctx);
    let is_bar = |y: &u16| {
        let at = Position::new(left - 1, *y);
        (kept.iter().rev())
            .find(|l| l.origin == grid.origin && l.buf.area.contains(at))
            .is_some_and(|l| cells::on_scroll_bar(&l.buf, at))
    };
    let line = Line {
        of,
        grid: *grid,
        layer: ui.layer_id(),
        left,
        bars: rows.clone().filter(is_bar).collect(),
        rows,
    };
    ctx.data_mut(|d| d.insert_temp(line_id(), line));
}

/// Whether `pos` is on the line the last pass offered, nothing over it.
pub(crate) fn on_line(ctx: &egui::Context, pos: Pos2) -> bool {
    line(ctx).is_some_and(|l| l.hit(ctx, pos).is_some())
}

/// The shell's input hook, once the key help has taken its pointer events: a press of the primary
/// button on the line the last pass offered, and its release, are the drag's, before egui sees
/// them; the moves between are read and passed on. Another button or the focus lost ends the drag
/// where it is (and is passed on), and so does what the last pass left over the line — a dialog or
/// a menu, the key help, which may have had the release — or a screen without it. The pointer
/// leaving the window does not: it may come back with the button down. Nor does the wheel, which a
/// trackpad's momentum turns after the press; a terminal's does (`term::Backend::take`).
pub(crate) fn input_hook(ctx: &egui::Context, events: &mut Vec<Event>) {
    let line = line(ctx);
    let mut drag = drag(ctx)
        .filter(|d| d.held && !help::is_open(ctx))
        .filter(|d| line.as_ref().is_some_and(|l| l.of == d.of && l.free(ctx)))
        .map(|d| Drag { to: None, ..d });
    events.retain(|e| {
        if let Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            ..
        } = e
        {
            let on = (line.as_ref()).and_then(|l| Some((l.of, l.hit(ctx, *pos)?)));
            if let Some((of, grab)) = on {
                drag = Some(Drag {
                    of,
                    grab,
                    at: pos.x,
                    to: None,
                    held: true,
                });
                return false;
            }
        }
        let Some(d) = drag.as_mut().filter(|d| d.held) else {
            return true;
        };
        match e {
            Event::PointerMoved(pos) => d.went(*pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                ..
            } => {
                d.went(*pos);
                d.held = false;
                return false;
            }
            Event::PointerButton { .. } | Event::WindowFocused(false) => d.held = false,
            _ => {}
        }
        true
    });
    ctx.data_mut(|d| match drag {
        Some(drag) => {
            d.insert_temp(drag_id(), drag);
        }
        None => d.remove::<Drag>(drag_id()),
    });
}

/// Before a pass: no line, until the pass offers one.
pub(crate) fn begin_pass(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Line>(line_id()));
}

/// After a pass: in a window the pointer over the line, or dragging it, is the horizontal-resize
/// cursor, whatever a field under it asked for.
pub(crate) fn end_pass(ctx: &egui::Context) {
    let Some(line) = line(ctx) else {
        return;
    };
    let over = ctx.input(|i| i.pointer.hover_pos());
    let over = over.is_some_and(|pos| line.hit(ctx, pos).is_some());
    if over || drag(ctx).is_some_and(|d| d.held && d.of == line.of) {
        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
}

/// A drag under way is over, its release gone elsewhere: the backend switched
/// (`gui::gestures_ended`), or a terminal's report says the button is up (`term::Backend::take`).
pub(crate) fn let_go(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Drag>(drag_id()));
}
