//! The scroll bars moved with the mouse (10 §6, M40-bars): one input for every bar
//! [`super::cells::scroll_bar`] draws but the key help's, which has the whole pointer while it is
//! open (`help::input_hook`) — the dialog kit's, the lists', the tree's, the git panel's, the
//! editor's, the text and hex viewers' and their previews' — in a window and in a terminal alike.
//!
//! - **A bar is offered** by the pass that draws it ([`rows`], [`input`]): its column's cells and
//!   its layer. No pass, no bar.
//! - **The pointer on one** is read from the raw input before the pass ([`input_hook`], the
//!   shell's), as the line between two panes is (`browser::split`): a press of the primary button
//!   on a bar and its release are the bar's and taken there, before egui sees them. So nothing else
//!   follows from them — no row clicked, no caret, no selection, no keyboard moved — and a press, a
//!   move and a release in one pass are each read where they were made (egui's hit test knows only
//!   where the pointer ended up). The moves are read and passed on.
//! - **What it does**: ↑ and ↓ a row; the thumb is dragged from where it was pressed, so grabbing
//!   it moves nothing, and taken to either end of the track it is at that end of the rows; the
//!   track is a page towards the pointer, or that place ([`Track`]). Only the rows move, as with
//!   the wheel: which row is the bar's is the screen's own.

use super::cells::{self, Cells, Grid};
use super::chrome::CELL;
use super::help;
use eframe::egui::{self, Event, Id, LayerId, PointerButton, Pos2};

/// How long a stream's thumb rests on a place before it is fetched, in seconds (06 §7.1, §7.2).
const REST: f64 = 0.1;

/// How far the pointer goes with the button down before a press on the track is a drag and no
/// click: egui's own distance.
const SLOP: f32 = 6.0;

/// A bar as a pass drew it.
#[derive(Debug, Clone)]
struct Bar {
    id: Id,
    grid: Grid,
    /// Its column: ↑, the track, ↓.
    cells: Cells,
    layer: LayerId,
}

/// What the primary button did on a bar, each at the pointer's height, in points.
#[derive(Debug, Clone, Copy)]
enum Act {
    Press(f32),
    Move(f32),
    Release(f32),
}

/// The part of a bar the button went down on; `Thumb` also a track pressed that is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Up,
    Down,
    Track,
    Thumb,
}

/// The bar under the button, as its own pass left it.
#[derive(Debug, Clone, Copy)]
struct Grip {
    id: Id,
    part: Part,
    /// Where the button went down, and where the pointer was last.
    from: f32,
    y: f32,
    /// The pointer's place on the track where the drag started and the rows' then (each 0 the top …
    /// 1 the end; [`dragged`]).
    base: (f64, f64),
    /// The rows' place as the last pass left it.
    at: f64,
}

/// The shell's record of the bars and the button.
#[derive(Debug, Clone, Default)]
struct Pointer {
    bars: Vec<Bar>,
    /// The bar the button holds.
    held: Option<Id>,
    /// The button went down on a bar: its release is not egui's, whatever ended the drag.
    down: bool,
    /// A press or a release of this pass was a bar's.
    used: bool,
    acts: Vec<(Id, Act)>,
    grip: Option<Grip>,
}

fn pointer_id() -> Id {
    Id::unique("sopen-scroll-bars")
}

fn pointer<R>(ctx: &egui::Context, read: impl FnOnce(&mut Pointer) -> R) -> R {
    ctx.data_mut(|d| read(d.get_temp_mut_or_default(pointer_id())))
}

/// The shell's input hook, after the key help and the line between two panes took theirs: the
/// primary button on a bar the last pass drew ([`Pointer`]). A drag ends where it is, its release
/// still taken, at another button, the focus lost, the key help, and what the last pass left over
/// the bar — a dialog or a menu, each a modal — or a screen without it; not at the wheel, nor the
/// pointer leaving the window.
pub(crate) fn input_hook(ctx: &egui::Context, events: &mut Vec<Event>) {
    let mut p = pointer(ctx, std::mem::take);
    (p.used, p.acts) = (false, Vec::new());
    let free = |bar: &Bar| ctx.memory(|m| m.is_above_modal_layer(bar.layer));
    p.held = (p.held)
        .filter(|id| !help::is_open(ctx) && (p.bars.iter()).any(|bar| bar.id == *id && free(bar)));
    let under = |bars: &[Bar], pos: Pos2| {
        let on = |bar: &&Bar| {
            (bar.grid.at(pos)).is_some_and(|at| bar.cells.contains(at))
                && ctx.layer_id_at(pos) == Some(bar.layer)
        };
        bars.iter().rev().find(on).map(|bar| bar.id)
    };
    events.retain(|e| match e {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            ..
        } => {
            p.held = under(&p.bars, *pos);
            p.down = p.held.is_some();
            p.used |= p.down;
            p.acts.extend(p.held.map(|id| (id, Act::Press(pos.y))));
            !p.down
        }
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            ..
        } => {
            p.used |= p.held.is_some();
            p.acts
                .extend(p.held.take().map(|id| (id, Act::Release(pos.y))));
            !std::mem::take(&mut p.down)
        }
        Event::PointerMoved(pos) => {
            p.acts.extend(p.held.map(|id| (id, Act::Move(pos.y))));
            true
        }
        Event::PointerButton { .. } | Event::WindowFocused(false) => {
            p.held = None;
            true
        }
        _ => true,
    });
    pointer(ctx, |kept| *kept = p);
}

/// Before a pass: no bar, until the pass draws one.
pub(crate) fn begin_pass(ctx: &egui::Context) {
    pointer(ctx, |p| p.bars.clear());
}

/// A drag under way is over, its release gone elsewhere: the backend switched
/// (`gui::gestures_ended`).
pub(crate) fn let_go(ctx: &egui::Context) {
    pointer(ctx, |p| *p = Pointer::default());
}

/// Whether a press or a release of this pass was a bar's, which its events do not hold: the owner's
/// input, where a pass looks for that.
pub(crate) fn used(ctx: &egui::Context) -> bool {
    pointer(ctx, |p| p.used)
}

/// Whether the button holds a bar, which egui's pointer does not say.
pub(crate) fn is_held(ctx: &egui::Context) -> bool {
    pointer(ctx, |p| p.held.is_some())
}

/// What a press on the track beside the thumb is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Track {
    /// A page towards it, once let go; dragged, the thumb comes under the pointer (the lists').
    Page,
    /// That place at once, and the thumb is then dragged from there (the text and hex viewers').
    Place,
}

/// What the pointer asks of the rows beside a bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Ask {
    /// A row on (1) or back (-1).
    Row(i64),
    /// A page on (1) or back (-1).
    Page(i64),
    /// The place of the thumb: 0 the top … 1 the end.
    To(f64),
}

/// The rows' place once the pointer has gone to `to` on the track (0 its top … 1 its end, and
/// beyond) from where the drag `base` started, both at once there: as far as the pointer, but that
/// the rows are at their top or their end where the pointer is at the track's — a thumb of one cell
/// stands for many rows, and grabbed in the middle of them it would stop short of the last.
fn dragged((from, at): (f64, f64), to: f64) -> f64 {
    let slope = match to < from {
        true if from > 0.0 => at / from,
        false if from < 1.0 => (1.0 - at) / (1.0 - from),
        _ => 1.0,
    };
    (at + (to - from) * slope).clamp(0.0, 1.0)
}

/// The scroll bar at cells `bar` of `grid` (a column: ↑, the track, ↓) of rows at the place `at`
/// (0 the top … 1 the end; `None`: nothing to scroll), offered under `id`, and what the pointer did
/// on it since the last pass: each thing asked of `ask`, in order, which carries it out and says
/// the rows' place then. Whether the button now holds the thumb.
///
/// A drag goes on from wherever the rows are: where something else scrolled them under the button —
/// the wheel, a key, a page that landed and made them more — the thumb is dragged from there, never
/// back.
pub(crate) fn input(
    ui: &egui::Ui,
    grid: &Grid,
    bar: Cells,
    id: Id,
    track: Track,
    at: Option<f64>,
    mut ask: impl FnMut(Ask) -> f64,
) -> bool {
    if bar.height < 3 {
        return false;
    }
    let offered = Bar {
        id,
        grid: *grid,
        cells: bar,
        layer: ui.layer_id(),
    };
    let (acts, held, grip) = pointer(ui.ctx(), |p| {
        p.bars.push(offered);
        let acts = std::mem::take(&mut p.acts).into_iter();
        let (mine, others): (Vec<_>, Vec<_>) = acts.partition(|(of, _)| *of == id);
        p.acts = others;
        (mine, p.held == Some(id), p.grip.take_if(|g| g.id == id))
    });
    let Some(mut at) = at else {
        return false;
    };
    let top = grid.rect(bar).top();
    // The row of the bar a height is on: 0 the ↑'s, the last the ↓'s, beyond them off it.
    let row = |y: f32| ((y - top) / CELL.y).floor() as i32;
    let last = i32::from(bar.height) - 1;
    let thumb = |at: f64| i32::from(cells::thumb_row(bar.height, Some(at as f32)));
    // The place on the track a height is at, the thumb's middle there, beyond its ends too.
    let room = f32::from(bar.height - 3).max(1.0) * CELL.y;
    let place = |y: f32| f64::from((y - (top + CELL.y) - CELL.y / 2.0) / room);
    let mut grip = grip.filter(|_| held || !acts.is_empty());
    if let Some(g) = (grip.as_mut()).filter(|g| g.part == Part::Thumb && g.at != at) {
        g.base = (place(g.y), at);
    }
    for (_, act) in acts {
        match act {
            Act::Press(y) => {
                // Dragged by the track, the thumb is under the pointer all the way.
                let under = (0.0, 0.0);
                let (part, base) = match row(y) {
                    r if r <= 0 => (Part::Up, under),
                    r if r >= last => (Part::Down, under),
                    r if r == thumb(at) => (Part::Thumb, (place(y), at)),
                    _ if track == Track::Place => {
                        at = ask(Ask::To(dragged(under, place(y))));
                        (Part::Thumb, under)
                    }
                    _ => (Part::Track, under),
                };
                let from = y;
                grip = Some(Grip {
                    id,
                    part,
                    from,
                    y,
                    base,
                    at,
                });
            }
            Act::Move(y) => {
                let Some(g) = &mut grip else { continue };
                if g.part == Part::Track && (y - g.from).abs() > SLOP {
                    g.part = Part::Thumb;
                }
                if g.part == Part::Thumb && y != g.y {
                    at = ask(Ask::To(dragged(g.base, place(y))));
                }
                (g.y, g.at) = (y, at);
            }
            Act::Release(y) => {
                let Some(g) = grip.take() else { continue };
                match g.part {
                    Part::Up if row(y) == 0 => at = ask(Ask::Row(-1)),
                    Part::Down if row(y) == last => at = ask(Ask::Row(1)),
                    Part::Thumb if y != g.y => at = ask(Ask::To(dragged(g.base, place(y)))),
                    Part::Track => match row(g.from) - thumb(at) {
                        0 => {}
                        by => at = ask(Ask::Page(by.signum().into())),
                    },
                    _ => {}
                }
            }
        }
    }
    let grip = grip.filter(|_| held);
    let holds = grip.is_some_and(|g| g.part == Part::Thumb);
    if grip.is_some() {
        pointer(ui.ctx(), |p| p.grip = grip);
    }
    holds
}

/// The first row on screen of a list's rows, which show from `top` of `max_top + 1` places, after
/// what the pointer did on their scroll bar at cells `bar` ([`input`]): the track a page, `page`
/// rows. Never which row is the list's bar.
pub(crate) fn rows(
    ui: &egui::Ui,
    grid: &Grid,
    bar: Cells,
    id: Id,
    page: usize,
    top: usize,
    max_top: usize,
) -> usize {
    let mut now = top.min(max_top) as u64;
    let max_top = max_top as u64;
    let at = share(now, max_top);
    input(ui, grid, bar, id, Track::Page, at, |ask| {
        now = asked(ask, page as u64, now, max_top);
        share(now, max_top).unwrap_or(0.0)
    });
    now as usize
}

/// The place of rows that show from `top` of `max_top + 1` places (`None`: nothing to scroll).
pub(crate) fn share(top: u64, max_top: u64) -> Option<f64> {
    (max_top > 0).then(|| top.min(max_top) as f64 / max_top as f64)
}

/// The first row on screen once rows that show from `top` of `max_top + 1` places, `page` of them,
/// have gone where `ask` says.
pub(crate) fn asked(ask: Ask, page: u64, top: u64, max_top: u64) -> u64 {
    let to = match ask {
        Ask::Row(by) => top.saturating_add_signed(by),
        Ask::Page(by) => top.saturating_add_signed(by.saturating_mul(page.max(1) as i64)),
        Ask::To(at) => (at * max_top as f64).round() as u64,
    };
    to.min(max_top)
}

/// How long the thumb has rested over a stream: a place it only passes is not fetched, only where
/// it has rested [`REST`], or is let go (06 §7.1, §7.2).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Rest(Option<(u64, f64)>);

impl Rest {
    /// Whether the thumb, held on `place`, has rested there long enough; until then a pass is asked
    /// for when it will have.
    pub(crate) fn on(&mut self, ctx: &egui::Context, place: u64) -> bool {
        let now = ctx.input(|i| i.time);
        let since = match self.0 {
            Some((at, since)) if at == place => since,
            _ => now,
        };
        self.0 = Some((place, since));
        let rested = now - since;
        if rested < REST {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(REST - rested));
        }
        rested >= REST
    }

    /// The thumb is let go.
    pub(crate) fn end(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests;
