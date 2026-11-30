//! The list's dialogs on the cell grid (10 §4–§6, X1b): a box of whole cells on the window's
//! grid, centred with its shadow, black on cyan; its frame a double line in box glyphs with the
//! title in its top line, one blank cell inside it (10 §6's margin), the DOS shadow two cells
//! right and one down — and inside, top to bottom, its [`Part`]s: texts wrapped at its width in
//! cells, its field, a check box, a row of `[ buttons ]`, rows that scroll. It is laid out from
//! what it says and the grid alone ([`layout`]), so where it stands is known before it is drawn
//! (the list blanks the cells under it first, cells.rs's rule for one buffer over another);
//! [`show`] draws it as one buffer of cells in an egui modal at its cells. The modal keeps what
//! it did for the egui dialogs — its layer over the list, a click outside it, the keyboard kept
//! in it — and each control is an egui interaction at its cells, so focus, Tab, and Enter or
//! Space on a focused button work as egui's widgets did.
//!
//! A field ([`field`], [`field_cells`]) is egui's `TextEdit` as the editing engine only —
//! typing, the cursor, the selection, the clipboard, IME — laid at the field's cells, where it
//! paints nothing (each of its shapes is a `Noop`); the cells show what it holds: black cells,
//! the text in white, the selection in the bar's colours while it has the focus, the caret the
//! cell it stands in (10 §5, §6; in a terminal the cursor goes there). F2's field in the list's
//! row is the same field.
//!
//! The shadow's cells are black: 10 §6 has them show the cells under them in dark grey, which
//! needs the layers below, and the window keeps none outside the tests (cells.rs's recording) —
//! black is the same in both backends.
//!
//! The parts the git panel's dialogs need (X4-kit, 10 §17): a row of choices — one of several,
//! `(•) word`, or any of several, `[X] word` — wrapped by cells, each choice a control of its
//! own; a message field of several rows ([`message`], [`message_cells`]), its text wrapped by
//! cells, Shift+Enter its new line and a plain Enter the dialog's; a list with a bar, its rows'
//! keys at the right, scrolled with the bar; and several fields and check boxes in one dialog,
//! Tab going through every control in the order of the parts. Their state is the caller's,
//! given by the id of each part ([`Inputs::by_id`], [`Input`]). A chosen choice reads as its
//! mark, never as a colour: the bar's colours are the focus's (10 §6), so the two never look
//! alike, and `SOPEN_CELLS`' text rows say which is chosen; `•` is of ambiguous width, so an
//! ambiguous-wide terminal gets §10's `.` there, at the source (T38). A button its dialog names
//! there ([`Input::Button`], X4-dialogs) takes the kit's presses as a choice does, so a Tab in the
//! same pass never hands a Space to the button it reaches (F-kit-tab).
//!
//! Rows that scroll ([`Part::Wrapped`], F-dialog-wrap) are the caller's, shared and kept while
//! they stay: the kit wraps them once a width and keeps them so, so a pass copies, wraps and
//! measures none of them, as a list's rows. [`wrap`] walks a text once, however long its line.
//!
//! Rows of choices give way too (F-restore-scroll): a run of them — a restore's entries, each a
//! row of its own with its notes under it, or one row of choices wrapped over many — scrolls in
//! its part where the box would otherwise stand past the grid's foot, as the rows that scroll do:
//! the wheel over it, its scroll bar on the box's right border, ↑ ↓ moving the keyboard to the
//! choice above or under, the rows following the keyboard. The choice with the keyboard is always
//! one they show, and only a choice the screen shows takes a press or a click — the last pass
//! that reached it ([`cells::OnScreen`]): the terminal prints none while input waits. A box that
//! stands whole without it is laid out exactly as before.
//!
//! A text shown whole ([`Part::Whole`], F-lost-line) — a destructive action's line of what is
//! lost, which its owner reads in full before Run — wraps over as many rows as it needs and never
//! loses one: the rows that scroll, the lists, the message fields and the runs of choices give way
//! first, the other texts are cut, and a grid that still cannot hold it leaves the box standing
//! past its foot ([`Layout::fits`]), which the git panel's dialogs never run. A box where no such
//! text would have been cut is laid out exactly as with a plain text.
//!
//! A box laid out for an ambiguous-wide terminal (F-wide-cut) — [`layout`] for the pass running
//! on this thread (`cells::pass_wide`, said before every pass of every context sopen runs), or
//! [`layout_in`] for a terminal given — measures, wraps and cuts what it says by the cells that
//! terminal lays it in ([`width_in`]: a glyph of ambiguous width two, the cut's `…` one): its
//! texts, its rows that scroll, its title, its lists' rows, its choices', check boxes' and
//! buttons' words and its fields' labels — so each leaves, in its own pen, the blanks the
//! printer moves a letter into ([`show`] draws a row that scrolls and a control over all its
//! cells there). [`prints_whole`] asks that printer whether a row drawn as [`show`] draws it is
//! cut all the same (a box line taken for a frame ends its run early). Laid out for any other
//! screen — every window, a terminal that draws such a glyph in one cell — a box is exactly as
//! before.
//!
//! In that terminal (F-wide-rest) a box line its printer takes for a frame's — not between two
//! letters — is drawn as the stand-in the printer sends for it there anyway (`cells::shown_in`),
//! so it ends no run early: in the box's title, its texts ([`Part::Text`], the delete question,
//! a value and its name), its rows that scroll, its controls' and choices' words, its labels and
//! its lists' rows. The line of what is lost is judged for Run as written ([`prints_whole`]: Run
//! is on only where the printer lays that very text whole) and drawn as written, in a box that
//! runs ([`Part::Whole`]) and one that does not ([`Part::Lost`]), so [`dialogs`]' `CUT_HERE` is
//! true of what shows; the rows that scroll are judged as drawn ([`prints_whole_shown`]). A control
//! wider than its cells (a choice wider than its row) is cut to them with "…" as that terminal
//! lays it. A field and a message field lay what they hold at that terminal's cells
//! ([`field_glyphs`]): a letter of ambiguous width in two, its second marked as a printed wide
//! glyph's is (`cells::put_laid`), which the printer takes as one glyph and moves nothing for —
//! so their engine has every glyph, the selection, the caret, a click and how far they scroll
//! where that terminal shows them.
//!
//! [`dialogs`]: crate::gui::browser::git_panel

use crate::gui::browser::keys::Mods;
use crate::gui::cells::fit_left_in;
use crate::gui::cells::{self, Buffer, Cells, Grid, Pen, Position};
/// The cells a text takes on the screen it is laid out for, and its start that fits there
/// (`cells`, F-wide-cut): the git panel's dialogs cut so too, to the plan's width and never past
/// the box, a plan's row there only while its reads are on their way, so it never widens the box
/// (F-box-jump).
pub use crate::gui::cells::{fit_start_in, width_in};
use crate::gui::chrome::{self, cga, CELL};
use crate::gui::term;
use eframe::egui::{self, Color32, Key, Sense};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use unicode_segmentation::UnicodeSegmentation;

/// The colour a text of a dialog is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// Black on cyan.
    Text,
    /// A hint: the dialog's weak colour.
    Weak,
    /// A refusal, a failure, a permanent delete: the dialog's error colour.
    Error,
}

impl Ink {
    fn pen(self) -> Pen {
        let p = chrome::PALETTE;
        let fg = match self {
            Ink::Text => p.dialog_text,
            Ink::Weak => p.dialog_weak,
            Ink::Error => p.dialog_error,
        };
        Pen::new(fg, p.dialog_back)
    }
}

/// A `[ label ]` of a dialog's row of buttons; one that is not `on` takes no focus and no click.
#[derive(Debug, Clone)]
pub struct Button {
    pub label: String,
    pub id: egui::Id,
    pub on: bool,
}

impl Button {
    pub fn new(label: &str, id: egui::Id) -> Self {
        Self {
            label: label.to_string(),
            id,
            on: true,
        }
    }
}

/// What a dialog's inside holds, top to bottom, before it is laid out.
#[derive(Debug, Clone)]
pub enum Part {
    /// A text in its ink, wrapped at the dialog's width.
    Text(String, Ink),
    /// A text the box shows whole (F-lost-line: a destructive action's line of what is lost,
    /// which its owner reads in full before Run): wrapped at the dialog's width as a
    /// [`Part::Text`], but it never loses a row to a short grid — the rows that scroll, the
    /// lists, the message fields and the runs of choices give way before it, and the other texts
    /// lose their last rows — so a box that cannot hold all of it stands past the grid's foot
    /// ([`Layout::fits`]). It ends a run of choices, so it never scrolls out of sight.
    Whole(String, Ink),
    /// A text that holds the keyboard for a dialog without a field (the delete dialog's
    /// question): an egui focus holder over its cells.
    Held(String, Ink, egui::Id),
    /// The line of what is lost in a box that does not run (where it runs it is a
    /// [`Part::Whole`], F-lost-line): a [`Part::Text`] in every way but one — in an
    /// ambiguous-wide terminal its box lines are drawn as written, never as the stand-ins the
    /// other texts take (F-wide-rest), as a [`Part::Whole`]'s are, so a box that says its terminal
    /// cuts the line shows it as that terminal's printer lays it, cut (F-wide-cut).
    Lost(String, Ink),
    Blank,
    /// The dialog's field, `label` before it (empty: the field takes the row).
    Field {
        label: String,
        id: egui::Id,
    },
    /// A check box, `[X] label` or `[ ] label`.
    Check {
        label: String,
        id: egui::Id,
    },
    /// Buttons, two blank cells apart.
    Buttons(Vec<Button>),
    /// Rows that scroll (a report's, a plan's, a result's): at most `most` on screen, from row
    /// `top`; each wrapped at the dialog's width. Shared ([`Wrapped`], F-dialog-wrap): the kit
    /// wraps them once a width and keeps them so, so a layout copies, wraps and measures none of
    /// them while the width stays, and a pass draws only those it shows. A dialog has one part of
    /// rows that scroll (a debug build asserts it).
    Wrapped {
        rows: Arc<Wrapped>,
        most: u16,
        top: usize,
    },
    /// A row of choices after `label` (empty: none), two blank cells apart and wrapped by cells
    /// under the first: one of several (`(•) word`, its [`Input::One`]) or, `many`, any of
    /// several (`[X] word`, its [`Input::Any`]). Each choice is a control of its own
    /// ([`choice_id`]): a click, or Space or Enter while it has the keyboard, chooses it — or
    /// turns it on or off — once a press. Rows of choices in a row of parts, with the texts among
    /// and after them, are one run that scrolls where the box would not stand whole otherwise
    /// ([`layout`], F-restore-scroll); where it stands is the kit's, by the first row's id.
    Choices {
        label: String,
        id: egui::Id,
        choices: Vec<String>,
        many: bool,
    },
    /// A message field ([`Input::Text`]): `label` on a row of its own (empty: none), then `rows`
    /// rows of black cells, its text wrapped by cells; past them it scrolls with the caret,
    /// ↑ ░ ↓ on the box's right border. Shift+Enter is a new line; a plain Enter is never
    /// typed, it is the dialog's — which takes it with exactly no modifiers (`keys::take`'s
    /// `Mods::None`): egui's `consume_key(Modifiers::NONE, …)` would take Shift+Enter too.
    Message {
        label: String,
        id: egui::Id,
        rows: u16,
    },
    /// A list with a bar ([`Input::List`]): at most `most` rows on screen, each its label at the
    /// left and its key at the right, a blank cell at either end; one control. ↑ ↓ PgUp PgDn
    /// Home End move the bar while it has the keyboard, the rows it shows following the bar;
    /// a click on a row, or Space or Enter, chooses the bar's row ([`Shown::chosen`]). Its rows
    /// are shared ([`Rows`]), measured once: a pass copies and measures none of them, and draws
    /// only those it shows.
    List {
        rows: Arc<Rows>,
        id: egui::Id,
        most: u16,
    },
    /// A value after its name (X4-lists: the log's entry shown whole): the name in the weak ink,
    /// the value in the text's from cell `at` of the dialog's inside, wrapped there by cells, its
    /// rows under its first — egui's grid of two columns; on a dialog too narrow for a cell after
    /// `at`, on rows of its own under the name, wrapped to the whole inside ([`named_room`]).
    Named {
        name: String,
        value: String,
        at: usize,
    },
}

/// The cells each row of a [`Part::Named`]'s value has in a dialog `width` cells wide inside: those
/// after `at`, or — where `at` leaves none — the whole inside, the value on rows of its own under
/// its name (none where the inside has no cell).
pub fn named_room(width: usize, at: usize) -> usize {
    match width > at {
        true => width - at,
        false => width,
    }
}

/// A row of a [`Part::List`]: its label, and its key at the right (empty: none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub key: String,
}

impl Row {
    pub fn new(label: &str, key: &str) -> Self {
        Self {
            label: label.to_string(),
            key: key.to_string(),
        }
    }
}

/// A list's rows and how many cells the widest wants, measured once when they are made: the
/// caller keeps them while they stay and gives the same ones to each pass's [`Part::List`] (the
/// branch chooser's can be 20,000).
#[derive(Debug, Default)]
pub struct Rows {
    all: Vec<Row>,
    widest: usize,
    /// What the widest wants in an ambiguous-wide terminal ([`width_in`]), measured the first time
    /// a box for one asks (F-wide-cut).
    widest_wide: std::sync::OnceLock<usize>,
}

impl Rows {
    pub fn new(all: Vec<Row>) -> Arc<Self> {
        let widest = all.iter().map(|r| row_wants(r, false)).max().unwrap_or(0);
        let widest_wide = std::sync::OnceLock::new();
        Arc::new(Self {
            all,
            widest,
            widest_wide,
        })
    }

    /// How many cells the widest row wants, `wide` or not ([`row_wants`]).
    fn widest_in(&self, wide: bool) -> usize {
        match wide {
            false => self.widest,
            true => *(self.widest_wide).get_or_init(|| {
                (self.all.iter())
                    .map(|r| row_wants(r, true))
                    .max()
                    .unwrap_or(0)
            }),
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.all
    }
}

/// The rows of a [`Part::Wrapped`], each its text and its ink, and how many cells the widest
/// wants, measured once when they are made; and the rows as last wrapped, at the width they were
/// wrapped to. The caller keeps them while they stay and gives the same ones to each pass's part;
/// a layout at a width they all fit takes them as made, at the width they were last wrapped to
/// those, shared. Not `Clone`: no pass copies them.
#[derive(Debug, Default)]
pub struct Wrapped {
    all: ScrollRows,
    widest: usize,
    /// The cells the widest takes as an ambiguous-wide terminal lays it ([`width_in`]), measured
    /// the first time a box for such a terminal asks (F-wide-cut).
    widest_wide: std::sync::OnceLock<usize>,
    /// The cells a box wants inside for them however narrow they are ([`Wrapped::at_least`]).
    floor: usize,
    laid: Mutex<Option<(usize, bool, ScrollRows)>>,
    /// Whether every row, wrapped at a width for an ambiguous-wide terminal, prints whole there
    /// ([`Wrapped::whole_at`]), and that width: asked once a width (F-wide-cut).
    whole: Mutex<Option<(usize, bool)>>,
}

/// Rows that scroll wrapped at a width, shared by the layouts at that width.
type ScrollRows = Arc<Vec<(String, Ink)>>;

impl Wrapped {
    pub fn new(all: Vec<(String, Ink)>) -> Arc<Self> {
        Self::at_least(all, 0)
    }

    /// [`Wrapped::new`], a box wanting at least `floor` cells inside for them however narrow they
    /// are ([`wants`]): a git dialog's plan waiting for its reads keeps the width its rows that
    /// last had (F-box-jump). They are wrapped as [`Wrapped::new`]'s are.
    pub fn at_least(all: Vec<(String, Ink)>, floor: usize) -> Arc<Self> {
        count(Work::Measured, all.len());
        let widest = all.iter().map(|(t, _)| cells::width(t)).max().unwrap_or(0);
        Arc::new(Self {
            all: Arc::new(all),
            widest,
            widest_wide: std::sync::OnceLock::new(),
            floor,
            laid: Mutex::default(),
            whole: Mutex::default(),
        })
    }

    /// Whether every row, wrapped at `width` for an ambiguous-wide terminal ([`Wrapped::at`]),
    /// prints whole there as drawn ([`prints_whole_shown`], a row without a glyph laid in two cells
    /// needing no asking): judged once a width and kept, so a pass that changes nothing measures
    /// none of the rows (F-wide-cut, F-dialog-wrap, F-wide-rest).
    pub fn whole_at(&self, width: usize) -> bool {
        let mut kept = self.whole.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, whole)) = *kept {
            if at == width {
                return whole;
            }
        }
        let rows = self.at(width, true);
        let whole = (rows.iter()).all(|(row, ink)| {
            width_in(row, true) == cells::width(row) || prints_whole_shown(row, *ink, width)
        });
        *kept = Some((width, whole));
        whole
    }

    /// How many cells the widest wants, as [`width_in`] measures it, `wide` or not.
    pub fn widest_in(&self, wide: bool) -> usize {
        match wide {
            false => self.widest,
            true => *(self.widest_wide).get_or_init(|| {
                count(Work::Measured, self.all.len());
                (self.all.iter())
                    .map(|(t, _)| width_in(t, true))
                    .max()
                    .unwrap_or(0)
            }),
        }
    }

    /// The rows as they were made.
    pub fn rows(&self) -> &[(String, Ink)] {
        &self.all
    }

    /// The rows each wrapped at `width` ([`wrap_in`], `wide` or not): as made where they all fit
    /// (`wrap` keeps a text that fits whole), else the ones kept for that width and terminal, else
    /// wrapped — a copy of them, counted ([`Work::Copied`]) — and kept.
    fn at(&self, width: usize, wide: bool) -> ScrollRows {
        if self.widest_in(wide) <= width {
            return self.all.clone();
        }
        let mut laid = self.laid.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, was, rows)) = &*laid {
            if (*at, *was) == (width, wide) {
                return rows.clone();
            }
        }
        let rows: ScrollRows = Arc::new(
            (self.all.iter())
                .flat_map(|(text, ink)| {
                    let rows = wrap_in(text, width, wide).into_iter();
                    rows.map(|row| (row, *ink))
                })
                .inspect(|(row, _)| count(Work::Copied, row.len()))
                .collect(),
        );
        *laid = Some((width, wide, rows.clone()));
        rows
    }
}

/// Where a list stands: the row its bar is on and the first row it shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bar {
    pub at: usize,
    pub top: usize,
}

/// The id of choice `k` of the row of choices `row` (its focus and its click).
pub fn choice_id(row: egui::Id, k: usize) -> egui::Id {
    row.with(("sopen-choice", k))
}

/// A kind of work the tests bound a pass by ([`work`]).
#[derive(Debug, Clone, Copy)]
enum Work {
    /// Graphemes of a message field's text cut into rows.
    Cut,
    /// Glyphs a message field's galley is laid with.
    Glyphs,
    /// Bytes of a message field's text compared to know its kept rows are still its own (the
    /// tests bound these themselves: a few times the text a pass).
    Checked,
    /// A list's rows measured, and rows that scroll measured.
    Measured,
    /// A list's rows drawn, and rows that scroll drawn.
    Drawn,
    /// Graphemes [`wrap`] measured.
    Wrapped,
    /// Bytes of rows that scroll wrapped at a width they were not kept for: a copy of them.
    Copied,
    /// A box laid out ([`layout`]).
    Laid,
    /// The choices of a run that scrolls a pass makes controls of ([`choice_rows_pass`]).
    Controls,
    /// Inputs of [`Inputs::by_id`] looked at to find a row of choices' state.
    Looked,
}

#[cfg(not(test))]
#[inline(always)]
fn count(_: Work, _: usize) {}

#[cfg(test)]
fn count(kind: Work, n: usize) {
    work::add(kind, n);
}

/// The work the message field, the list, the rows that scroll and [`super::wrap`] do, counted by
/// kind for the tests' bounds on a pass; past the budget a test sets it panics before the work,
/// so a pass that would take minutes fails at once.
#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Done {
        pub cut: usize,
        pub glyphs: usize,
        pub checked: usize,
        pub measured: usize,
        pub drawn: usize,
        pub wrapped: usize,
        pub copied: usize,
        pub laid: usize,
        pub controls: usize,
        pub looked: usize,
    }

    thread_local! {
        static DONE: Cell<Done> = Cell::new(Done::default());
        static BUDGET: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// The work counted since the last call.
    pub fn take() -> Done {
        DONE.with(|d| d.replace(Done::default()))
    }

    /// The most of any one kind but the bytes compared and the boxes laid out until the next
    /// [`take`] (`None`: no bound).
    pub fn budget(most: Option<usize>) {
        BUDGET.with(|b| b.set(most));
    }

    pub(super) fn add(kind: super::Work, n: usize) {
        let mut done = DONE.with(Cell::get);
        let c = match kind {
            super::Work::Cut => &mut done.cut,
            super::Work::Glyphs => &mut done.glyphs,
            super::Work::Checked => &mut done.checked,
            super::Work::Measured => &mut done.measured,
            super::Work::Drawn => &mut done.drawn,
            super::Work::Wrapped => &mut done.wrapped,
            super::Work::Copied => &mut done.copied,
            super::Work::Laid => &mut done.laid,
            super::Work::Controls => &mut done.controls,
            super::Work::Looked => &mut done.looked,
        };
        *c += n;
        let now = *c;
        DONE.with(|d| d.set(done));
        let bounded = !matches!(
            kind,
            super::Work::Checked | super::Work::Laid | super::Work::Looked
        );
        if let (Some(most), true) = (BUDGET.with(Cell::get), bounded) {
            assert!(now <= most, "over the work budget of {most}: {done:?}");
        }
    }
}

/// A part at its cells.
#[derive(Debug, Clone)]
enum Placed {
    Text(Position, String, Pen),
    Held(Cells, egui::Id),
    Field(Cells, egui::Id),
    Check(Cells, String, egui::Id),
    Button(Cells, Button),
    Scroll {
        cells: Cells,
        rows: ScrollRows,
        top: usize,
    },
    /// Choice `k` of the row of choices `row`: its cells and its word.
    Choice {
        cells: Cells,
        word: String,
        row: egui::Id,
        k: usize,
        many: bool,
    },
    Message(Cells, egui::Id),
    List {
        cells: Cells,
        rows: Arc<Rows>,
        id: egui::Id,
    },
    /// A run of rows of choices that scrolls (F-restore-scroll): `rows` rows, `cells` the ones it
    /// shows; its texts and choices (`items`), each with its row in the run and laid on row 0 —
    /// counted whole, a run may have more rows than a cell's `u16` — and drawn on the row of
    /// `cells` it shows on, in the order of their rows; its choices as controls (`members`, made
    /// once here, not each pass) and what they are (`print`: their ids, places and words, hashed);
    /// `id` its first row's.
    ChoiceRows {
        cells: Cells,
        rows: usize,
        id: egui::Id,
        items: Vec<(usize, Placed)>,
        members: Vec<Member>,
        print: u64,
    },
}

/// A dialog laid out on the window's grid: its box, its title and its parts at their cells.
#[derive(Debug, Clone)]
pub struct Layout {
    grid: Grid,
    frame: Cells,
    title: String,
    placed: Vec<Placed>,
    /// Laid out for an ambiguous-wide terminal ([`layout_in`]): its title and its rows that scroll
    /// are drawn for one too ([`show`]).
    wide: bool,
    /// Its rows that scroll and the width they are wrapped at, which [`Layout::scroll_prints_whole`]
    /// judges when it is asked, never in the layout itself.
    wrapped: Option<(Arc<Wrapped>, usize)>,
}

/// The whole window's grid, for a dialog shown with no title or status row around it (the
/// tests' hosts); the browser gives the area between them ([`super::Ops::dialogs`]).
pub fn grid(ctx: &egui::Context) -> Grid {
    Grid::over(ctx.content_rect())
}

/// `text` in rows of at most `room` cells: whole when it fits; else broken at its last blank that
/// fits (the blank dropped), or — a word longer than the row — after its last whole glyph, a glyph
/// wider than the row alone on a row of its own; after a break, blanks alone make no row. In one
/// walk over the text ([`wrap_measured`]).
pub fn wrap(text: &str, room: usize) -> Vec<String> {
    wrap_measured(text, room).0
}

/// [`wrap`] by the cells a dialog's row takes for `text` ([`width_in`]): as the grid has them, or —
/// `wide` — as an ambiguous-wide terminal lays them (F-wide-cut).
pub fn wrap_in(text: &str, room: usize, wide: bool) -> Vec<String> {
    wrap_measured_in(text, room, wide).0
}

/// [`wrap`]'s rows and how many graphemes it measured: each row its own and the first past it,
/// never what is left of the text — a row broken at a blank measures the glyphs after the blank
/// again for the next, so at most about twice the text's (F-dialog-wrap: measuring the rest at
/// each row took minutes on a line of a mebibyte). The count is for a caller that bounds its own
/// work (the details pane's tests).
pub fn wrap_measured(text: &str, room: usize) -> (Vec<String>, usize) {
    wrap_measured_in(text, room, false)
}

/// [`wrap_measured`] by [`width_in`]'s cells, `wide` or not.
fn wrap_measured_in(text: &str, room: usize, wide: bool) -> (Vec<String>, usize) {
    let room = room.max(1);
    // `text[start..]` is blank (or empty) once `start` is past its last glyph that is not.
    let end = text.trim_end().len();
    let (mut rows, mut start, mut measured) = (vec![], 0, 0);
    while rows.is_empty() || start < end {
        let rest = &text[start..];
        let (mut used, mut cut, mut blank, mut over, mut walked) = (0, 0, None, false, 0);
        for (i, g) in rest.grapheme_indices(true) {
            walked += 1;
            let w = match cells::width(g) {
                w if wide => term::laid_cells(g, w),
                w => w,
            };
            if g == " " && i > 0 {
                blank = Some(i);
            }
            if used + w > room {
                over = true;
                break;
            }
            used += w;
            cut = i + g.len();
        }
        count(Work::Wrapped, walked);
        measured += walked;
        // What is left fits: it is the last row.
        if !over {
            break;
        }
        let (row, next) = match blank {
            Some(b) if b <= cut => (&rest[..b], b + 1),
            // A glyph wider than the row alone: it goes on a row of its own, cut there.
            _ if cut == 0 => {
                let first = rest.graphemes(true).next().map_or(rest.len(), str::len);
                (&rest[..first], first)
            }
            _ => (&rest[..cut], cut),
        };
        rows.push(row.to_string());
        start += next;
    }
    if start < end || rows.is_empty() {
        rows.push(text[start..].to_string());
    }
    (rows, measured)
}

/// How many cells a part wants in a row to stand whole: its texts' as [`width_in`] measures them,
/// `wide` or not.
fn wants(part: &Part, wide: bool) -> usize {
    let w = |t: &str| width_in(t, wide);
    match part {
        Part::Text(text, _)
        | Part::Whole(text, _)
        | Part::Held(text, _, _)
        | Part::Lost(text, _) => width_in(text, wide),
        Part::Named { value, at, .. } => at + width_in(value, wide),
        Part::Blank => 0,
        Part::Field { label, .. } if label.is_empty() => FIELD,
        Part::Field { label, .. } => w(label) + 1 + FIELD,
        Part::Check { label, .. } => w(label) + 4,
        Part::Buttons(all) => {
            let each: usize = all.iter().map(|b| w(&b.label) + 4).sum();
            each + 2 * all.len().saturating_sub(1)
        }
        Part::Wrapped { rows, .. } => rows.widest_in(wide).max(rows.floor),
        Part::Choices { label, choices, .. } => {
            let each: usize = choices.iter().map(|c| w(c) + 4).sum();
            lead(label, wide) + each + 2 * choices.len().saturating_sub(1)
        }
        Part::Message { label, .. } => w(label).max(FIELD),
        Part::List { rows, .. } => rows.widest_in(wide),
    }
}

/// The fewest cells a field has.
const FIELD: usize = 12;

/// The cells a row of choices' label takes before its first choice: the label and a blank, as
/// [`width_in`] measures them, `wide` or not.
fn lead(label: &str, wide: bool) -> usize {
    match width_in(label, wide) {
        0 => 0,
        w => w + 1,
    }
}

/// How many cells a list's row wants: a blank, its label, two blanks and its key, a blank — as
/// [`width_in`] measures them, `wide` or not.
fn row_wants(row: &Row, wide: bool) -> usize {
    count(Work::Measured, 1);
    let w = |t: &str| width_in(t, wide);
    match w(&row.key) {
        0 => w(&row.label) + 2,
        key => w(&row.label) + 2 + key + 2,
    }
}

/// Where each choice of a row after `label` stands in a dialog `width` cells wide: its row, its
/// first cell and its cells (`(•) ` and its word). Two blank cells apart; one that does not fit
/// in what is left of a row starts the next, under the first choice — or at the row's start,
/// where the label leaves no room there for the widest. A choice wider than a row is cut. Its
/// cells are [`width_in`]'s, `wide` or not: in an ambiguous-wide terminal a choice's cells hold
/// the blanks its letters move into, in its own pen (F-wide-cut).
fn choice_places(
    label: &str,
    choices: &[String],
    width: usize,
    wide: bool,
) -> Vec<(usize, usize, usize)> {
    let lead = lead(label, wide);
    let wants = |c: &String| width_in(c, wide) + 4;
    let widest = choices.iter().map(wants).max().unwrap_or(0);
    let under = if lead + widest <= width { lead } else { 0 };
    let (mut row, mut x) = (0, lead);
    let mut out = vec![];
    for c in choices {
        let w = wants(c);
        // Something stands before it in its row (the label, a choice): it may go to the next.
        let taken = if row == 0 { x > 0 } else { x > under };
        if x + w > width && taken {
            row += 1;
            x = under;
        }
        out.push((row, x, w.min(width.saturating_sub(x))));
        x += w + 2;
    }
    out
}

/// `row` cut to end in "…" within `room` cells as [`width_in`] measures them, `wide` or not: a
/// text with rows below it that do not fit.
fn cut_short(row: &str, room: usize, wide: bool) -> String {
    let mut s = match wide {
        false => cells::fit_start(row, room.saturating_sub(1)),
        true => {
            let mut used = 0;
            (row.graphemes(true))
                .take_while(|g| {
                    used += width_in(g, true);
                    used < room
                })
                .collect()
        }
    };
    if !s.ends_with('…') {
        s.push('…');
    }
    s
}

/// The most cells a dialog's inside takes on a wide window, unless its nominal width is more: a
/// longer text wraps by cells — a box as wide as the window buys nothing where a path still
/// wraps, and looks loose.
const WIDEST: usize = 76;

/// How many cells wide a dialog's inside is on a grid `cols` wide when its texts want `wanted`:
/// `nominal` at least, at most [`WIDEST`] or `nominal` (the larger), and never more than the grid
/// less eight (the box's border and margin, its shadow, a cell clear at either side). The key
/// help's box is as wide by the same rule (`gui::help`).
pub fn inside_width(cols: u16, nominal: usize, wanted: usize) -> usize {
    let room = usize::from(cols.saturating_sub(8)).max(1);
    wanted
        .max(nominal)
        .min(nominal.max(WIDEST.min(room)))
        .min(room)
}

/// A box `w` × `h` cells centred on `grid` with its shadow (two cells right, one down).
pub fn centred(grid: Grid, w: u16, h: u16) -> Cells {
    let x = grid.cols.saturating_sub(w.saturating_add(2)) / 2;
    let y = grid.rows.saturating_sub(h.saturating_add(1)) / 2;
    Cells::new(x, y, w, h)
}

/// The two strips of the shadow of the box `frame`: right of it from its second row, under it
/// from its third column.
pub fn shadow_of(frame: Cells) -> [Cells; 2] {
    let f = frame;
    [
        Cells::new(f.right(), f.y + 1, 2, f.height),
        Cells::new(f.x + 2, f.bottom(), f.width, 1),
    ]
}

/// The shadow of the box `frame` in `buf`: black cells (see the module's header).
pub fn shadow(buf: &mut Buffer, frame: Cells) {
    let pen = Pen::new(cga::DARK_GRAY, cga::BLACK);
    for strip in shadow_of(frame) {
        cells::fill(buf, strip, pen);
    }
}

/// The dialog titled `title` with `parts`, on `grid`: as wide as its widest part wants, by
/// [`inside_width`]'s rule, and as tall as its parts; where the grid is too short, the rows that
/// scroll give way first, then the tallest text loses its last rows ("…") — never a text shown
/// whole ([`Part::Whole`], F-lost-line). Where that box would still stand past the grid's foot,
/// it is laid again with its runs of choices among what gives way first ([`choice_runs`],
/// F-restore-scroll): a box that stands whole without them keeps every choice where it was. A
/// text shown whole that the grid cannot hold beside one row of each part that gives way leaves
/// the box standing past its foot. Centred with its shadow ([`centred`]).
pub fn layout(grid: Grid, title: &str, nominal: usize, parts: &[Part]) -> Layout {
    // The pass's terminal is read here: a box is laid out inside a pass (`cells::pass_wide`). The
    // tests lay boxes out between passes too.
    #[cfg(not(test))]
    debug_assert!(cells::in_pass(), "a dialog laid out outside a pass");
    layout_in(grid, title, nominal, parts, cells::pass_wide())
}

/// [`layout`] for a screen that draws a glyph of ambiguous width in two cells (`wide`: an
/// ambiguous-wide terminal) or in one: `wide`, its texts — [`Part::Text`], [`Part::Whole`],
/// [`Part::Held`] and a [`Part::Named`]'s value — are measured and wrapped by the cells that
/// terminal lays them in ([`width_in`]), so each row leaves the blanks its printer moves a letter
/// into (F-wide-cut); not `wide`, it is [`layout`] exactly.
pub fn layout_in(grid: Grid, title: &str, nominal: usize, parts: &[Part], wide: bool) -> Layout {
    count(Work::Laid, 1);
    let wanted = (parts.iter().map(|part| wants(part, wide)))
        .chain([nominal, width_in(title, wide) + 2])
        .max()
        .unwrap_or(nominal);
    let width = inside_width(grid.cols, nominal, wanted);
    // The cells a text's rows have: a value after its name, those `named_room` gives it.
    let room_of = |part: &Part| match part {
        Part::Named { at, .. } => named_room(width, *at),
        _ => width,
    };
    // A value with no cell beside its name stands under it: its name a row of its own.
    let under = |part: &Part| matches!(part, Part::Named { at, .. } if width <= *at);
    // Each part's rows: texts wrapped, rows that scroll as many as they may show.
    let mut texts: Vec<Vec<String>> = (parts.iter())
        .map(|part| match part {
            Part::Text(text, _)
            | Part::Whole(text, _)
            | Part::Held(text, _, _)
            | Part::Lost(text, _) => wrap_in(text, width, wide),
            Part::Named { value, .. } => match room_of(part) {
                0 => vec![],
                room => wrap_in(value, room, wide),
            },
            _ => vec![],
        })
        .collect();
    // The rows that scroll, wrapped at the width (kept by their rows while it stays), and how many
    // may show. One part of them: a second would need its rows copied after the first's.
    let wrapped = |part: &&Part| matches!(part, Part::Wrapped { .. });
    debug_assert!(
        parts.iter().filter(wrapped).count() <= 1,
        "two parts of rows that scroll"
    );
    let (scrolled, most): (ScrollRows, usize) = (parts.iter())
        .find_map(|part| match part {
            Part::Wrapped { rows, most, .. } => Some((rows.at(width, wide), usize::from(*most))),
            _ => None,
        })
        .unwrap_or_default();
    let places: Vec<Vec<(usize, usize, usize)>> = (parts.iter())
        .map(|part| match part {
            Part::Choices { label, choices, .. } => choice_places(label, choices, width, wide),
            _ => vec![],
        })
        .collect();
    // The rows each list and message field shows; they give way with the rows that scroll.
    let lists: Vec<usize> = (parts.iter())
        .map(|part| match part {
            Part::List { rows, most, .. } => rows.all.len().min(usize::from(*most)).max(1),
            Part::Message { rows, .. } => usize::from(*rows).max(1),
            _ => 0,
        })
        .collect();
    // A part's own rows: none for the rows that scroll, a list's and a message field's (`give`).
    let tall = |i: usize, texts: &[Vec<String>]| -> usize {
        match &parts[i] {
            Part::Text(..) | Part::Whole(..) | Part::Held(..) | Part::Lost(..) => texts[i].len(),
            part @ Part::Named { .. } => texts[i].len() + usize::from(under(part)),
            Part::Wrapped { .. } | Part::List { .. } => 0,
            Part::Message { label, .. } => usize::from(!label.is_empty()),
            Part::Choices { .. } => places[i].last().map_or(1, |p| p.0 + 1),
            _ => 1,
        }
    };
    // The box is its rows, two border rows and two margin rows; its shadow one more.
    let fits = usize::from(grid.rows).saturating_sub(5);
    // The parts on `fits` rows, `runs` of choices among what gives way: the rows that scroll, a
    // list's, a message field's and each of `runs` (its rows at its first part) give way first,
    // the most first, down to one each; then the tallest text outside `runs` loses its last rows.
    // How many rows that scroll show, what each list, message field and run shows, the inside.
    // Each part is counted once, so a run of 20,000 entries costs its parts and the rows it gives
    // way, never the one times the other.
    let give_way = |texts: &mut Vec<Vec<String>>, runs: &[Range<usize>]| {
        let in_run = |i: usize| runs.iter().any(|r| r.contains(&i));
        let mut fixed: usize = (0..parts.len())
            .filter(|&i| !in_run(i))
            .map(|i| tall(i, texts))
            .sum();
        let mut give = lists.clone();
        for r in runs {
            give[r.start] = r.clone().map(|i| tall(i, texts)).sum();
        }
        // What gives way, and the texts that may lose rows — never one shown whole: a few parts,
        // whatever the rest.
        let gives: Vec<usize> = (0..give.len()).filter(|&i| give[i] > 0).collect();
        let whole = |i: usize| matches!(parts[i], Part::Whole(..));
        let cuts: Vec<usize> = (0..texts.len())
            .filter(|&i| texts[i].len() > 1 && !in_run(i) && !whole(i))
            .collect();
        let (mut shown, mut given) = (scrolled.len().min(most), give.iter().sum::<usize>());
        loop {
            if fixed + shown + given <= fits {
                break;
            }
            let big = (gives.iter().copied())
                .filter(|&i| give[i] > 1)
                .max_by_key(|&i| give[i]);
            match big {
                Some(i) if give[i] > shown || shown <= 1 => {
                    (give[i], given) = (give[i] - 1, given - 1)
                }
                _ if shown > 1 => shown -= 1,
                _ => break,
            }
        }
        while fixed + shown + given > fits {
            let Some(i) = (cuts.iter().copied())
                .filter(|&i| texts[i].len() > 1)
                .max_by_key(|&i| texts[i].len())
            else {
                break;
            };
            let tallest = &mut texts[i];
            tallest.pop();
            if let Some(last) = tallest.last_mut() {
                *last = cut_short(last, room_of(&parts[i]), wide);
            }
            fixed -= 1;
        }
        (shown, give, fixed + shown + given)
    };
    // Laid with its choices whole, as ever; a box that would then stand past the grid's foot
    // (`Layout::fits`) is laid again from its texts as wrapped, its runs of choices giving way
    // too — before any text is cut (F-restore-scroll).
    let runs = choice_runs(parts);
    let uncut = (!runs.is_empty()).then(|| texts.clone());
    let mut scrolling: &[Range<usize>] = &[];
    let (mut shown, mut give, mut inside) = give_way(&mut texts, scrolling);
    if let Some(uncut) = uncut.filter(|_| inside + 4 > usize::from(grid.rows)) {
        (texts, scrolling) = (uncut, &runs);
        (shown, give, inside) = give_way(&mut texts, scrolling);
    }
    // The runs that gave way: each its rows and the rows it shows.
    let scrolled_runs: Vec<(Range<usize>, usize, usize)> = (scrolling.iter())
        .map(|r| {
            (
                r.clone(),
                r.clone().map(|i| tall(i, &texts)).sum(),
                give[r.start],
            )
        })
        .filter(|(_, rows, shows)| shows < rows)
        .collect();
    // Rows are counted whole (a run of 70,000 entries stands past a cell's `u16` as laid whole)
    // and a cell's row is the nearest it can be.
    let cell = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let frame = centred(grid, cell(width + 4), cell(inside + 4));
    let (x0, mut y) = (frame.x + 2, usize::from(frame.y) + 2);
    let width = width as u16;
    // Each part placed, with the row it stands on.
    let mut placed: Vec<(usize, Placed)> = vec![];
    // A text, a label, a name: in an ambiguous-wide terminal as its printer sends it, a box line
    // it takes for a frame's its stand-in, so the run goes on to the blanks after
    // (`cells::shown_in`, F-wide-rest) — but the line of what is lost in a box that does not run
    // ([`Part::Lost`]), as written.
    let own = |text: String| match cells::shown_in(&text, wide) {
        std::borrow::Cow::Owned(shown) => shown,
        std::borrow::Cow::Borrowed(_) => text,
    };
    let label_at = |placed: &mut Vec<(usize, Placed)>, y: usize, label: &str| {
        let label = fit_start_in(&cells::shown_in(label, wide), usize::from(width), wide);
        let text = Placed::Text(Position::new(x0, cell(y)), label, Ink::Text.pen());
        placed.push((y, text));
    };
    // A run that scrolls, its parts placed as if it stood whole (where its items start, its first
    // row, its rows, the rows it shows, its first row's id), and the part after it.
    type Run = (usize, usize, usize, usize, egui::Id);
    let close = |placed: &mut Vec<(usize, Placed)>, y: &mut usize, run: Run| {
        let (at, top, rows, shows, id) = run;
        let items: Vec<(usize, Placed)> = (placed.split_off(at).into_iter())
            .map(|(row, item)| (row - top, on_row(item, 0)))
            .collect();
        let members = (items.iter())
            .filter_map(|(line, item)| match item {
                Placed::Choice {
                    cells,
                    row,
                    k,
                    many,
                    ..
                } => Some(Member {
                    row: *row,
                    k: *k,
                    many: *many,
                    line: *line,
                    cells: *cells,
                }),
                _ => None,
            })
            .collect();
        let print = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (line, item) in &items {
                if let Placed::Choice {
                    cells,
                    word,
                    row,
                    k,
                    ..
                } = item
                {
                    (line, cells.x, word, row, k).hash(&mut h);
                }
            }
            h.finish()
        };
        let cells = Cells::new(x0, cell(top), width, cell(shows));
        placed.push((
            top,
            Placed::ChoiceRows {
                cells,
                rows,
                id,
                items,
                members,
                print,
            },
        ));
        *y = top + shows;
    };
    let mut open: Option<(usize, Run)> = None;
    for (i, (part, rows)) in parts.iter().zip(texts).enumerate() {
        if let Some((_, run)) = open.filter(|(end, _)| *end == i) {
            open = None;
            close(&mut placed, &mut y, run);
        }
        if let Some((r, all, shows)) = scrolled_runs.iter().find(|(r, ..)| r.start == i) {
            let id = match part {
                Part::Choices { id, .. } => *id,
                _ => egui::Id::NULL,
            };
            open = Some((r.end, (placed.len(), y, *all, *shows, id)));
        }
        match part {
            Part::Text(_, ink)
            | Part::Whole(_, ink)
            | Part::Held(_, ink, _)
            | Part::Lost(_, ink) => {
                // The line of what is lost as written (F-wide-rest): in a box that runs the printer
                // lays that text itself whole (Run's judgment), and in one that does not it is cut
                // as `CUT_HERE` says.
                let written = matches!(part, Part::Lost(..) | Part::Whole(..));
                if let Part::Held(_, _, id) = part {
                    let cells = Cells::new(x0, cell(y), width, cell(rows.len()));
                    placed.push((y, Placed::Held(cells, *id)));
                }
                for row in rows {
                    let row = if written { row } else { own(row) };
                    placed.push((y, Placed::Text(Position::new(x0, cell(y)), row, ink.pen())));
                    y += 1;
                }
                continue;
            }
            Part::Named { name, at, .. } => {
                // In an ambiguous-wide terminal a name beside its value is cut to the cells
                // before it, as that terminal lays it: the blanks its letters take are its own,
                // not the value's (F-wide-rest).
                let room = match under(part) || !wide {
                    true => usize::from(width),
                    false => at.saturating_sub(1),
                };
                let name = fit_start_in(&cells::shown_in(name, wide), room, wide);
                let text = Placed::Text(Position::new(x0, cell(y)), name, Ink::Weak.pen());
                placed.push((y, text));
                // Beside the name, from cell `at`; else on the rows under it, from the left.
                let x = match under(part) {
                    true => {
                        y += 1;
                        x0
                    }
                    false => x0 + u16::try_from(*at).unwrap_or(u16::MAX),
                };
                for row in rows {
                    let text = Placed::Text(Position::new(x, cell(y)), own(row), Ink::Text.pen());
                    placed.push((y, text));
                    y += 1;
                }
                continue;
            }
            Part::Blank => {}
            Part::Field { label, id } => {
                let mut at = x0;
                if !label.is_empty() {
                    let label =
                        fit_start_in(&cells::shown_in(label, wide), usize::from(width), wide);
                    at += width_in(&label, wide) as u16 + 1;
                    let text = Placed::Text(Position::new(x0, cell(y)), label, Ink::Text.pen());
                    placed.push((y, text));
                }
                let end = x0 + width;
                let cells = Cells::new(at.min(end), cell(y), end.saturating_sub(at), 1);
                placed.push((y, Placed::Field(cells, *id)));
            }
            Part::Check { label, id } => {
                let w = (width_in(label, wide) as u16 + 4).min(width);
                let cells = Cells::new(x0, cell(y), w, 1);
                placed.push((y, Placed::Check(cells, label.clone(), *id)));
            }
            Part::Buttons(all) => {
                let mut at = x0;
                for b in all {
                    let w = width_in(&b.label, wide) as u16 + 4;
                    let w = w.min((x0 + width).saturating_sub(at));
                    let button = Placed::Button(Cells::new(at, cell(y), w, 1), b.clone());
                    placed.push((y, button));
                    at = at.saturating_add(w + 2);
                }
            }
            Part::Wrapped { top, .. } => {
                let max_top = scrolled.len().saturating_sub(shown);
                let scroll = Placed::Scroll {
                    cells: Cells::new(x0, cell(y), width, cell(shown)),
                    rows: scrolled.clone(),
                    top: (*top).min(max_top),
                };
                placed.push((y, scroll));
                y += shown;
                continue;
            }
            Part::Choices {
                label,
                id,
                choices,
                many,
            } => {
                if !label.is_empty() {
                    label_at(&mut placed, y, label);
                }
                for (k, (word, &(row, x, w))) in choices.iter().zip(&places[i]).enumerate() {
                    let choice = Placed::Choice {
                        cells: Cells::new(x0 + x as u16, cell(y + row), w as u16, 1),
                        word: word.clone(),
                        row: *id,
                        k,
                        many: *many,
                    };
                    placed.push((y + row, choice));
                }
                y += places[i].last().map_or(1, |p| p.0 + 1);
                continue;
            }
            Part::Message { label, id, .. } => {
                if !label.is_empty() {
                    label_at(&mut placed, y, label);
                    y += 1;
                }
                let cells = Cells::new(x0, cell(y), width, cell(give[i]));
                placed.push((y, Placed::Message(cells, *id)));
                y += give[i];
                continue;
            }
            Part::List { rows, id, .. } => {
                let list = Placed::List {
                    cells: Cells::new(x0, cell(y), width, cell(give[i])),
                    rows: rows.clone(),
                    id: *id,
                };
                placed.push((y, list));
                y += give[i];
                continue;
            }
        }
        y += 1;
    }
    if let Some((_, run)) = open {
        close(&mut placed, &mut y, run);
    }
    // Its rows that scroll and their width, for `scroll_prints_whole` to judge where it is asked.
    let wrapped = (parts.iter()).find_map(|part| match part {
        Part::Wrapped { rows, .. } => Some((rows.clone(), usize::from(width))),
        _ => None,
    });
    Layout {
        grid,
        frame,
        wide,
        wrapped,
        title: title.to_string(),
        placed: placed.into_iter().map(|(_, p)| p).collect(),
    }
}

/// A run's text or choice `item` moved to row `y`.
fn on_row(item: Placed, y: u16) -> Placed {
    match item {
        Placed::Text(at, text, pen) => Placed::Text(Position::new(at.x, y), text, pen),
        Placed::Choice {
            cells: c,
            word,
            row,
            k,
            many,
        } => Placed::Choice {
            cells: Cells::new(c.x, y, c.width, c.height),
            word,
            row,
            k,
            many,
        },
        other => other,
    }
}

/// The runs of rows of choices in `parts`, each with the texts among and after its rows (a
/// restore's entries and the notes under them): from a row of choices to the last row of choices
/// or text that follows it unbroken — but a text in the error colour (a quick edit's failing
/// check: why Run is off) or one shown whole ([`Part::Whole`]) ends it, so it never scrolls out
/// of sight. Each scrolls as one part where the box would not stand whole otherwise
/// ([`layout`], F-restore-scroll).
fn choice_runs(parts: &[Part]) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut i = 0;
    while i < parts.len() {
        if !matches!(parts[i], Part::Choices { .. }) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        let goes_on = |part: Option<&Part>| match part {
            Some(Part::Text(_, ink) | Part::Lost(_, ink)) => *ink != Ink::Error,
            Some(Part::Choices { .. }) => true,
            _ => false,
        };
        while goes_on(parts.get(i)) {
            i += 1;
        }
        out.push(start..i);
    }
    out
}

impl Layout {
    /// The box, and its shadow's two strips: right of it from its second row, under it from its
    /// third column.
    fn rects(&self) -> [Cells; 3] {
        let [right, under] = shadow_of(self.frame);
        [self.frame, right, under]
    }

    /// Whether the box stands whole on its grid: one whose parts that never give way (fields,
    /// check boxes, buttons, the texts shown whole, and one row of each part that does) are more
    /// than the grid holds stands past its foot (X4-dialogs, F-lost-line).
    pub fn fits(&self) -> bool {
        self.frame.intersection(self.grid.all()) == self.frame
    }

    /// How many cells wide its inside is: what its texts are wrapped at.
    pub fn width(&self) -> usize {
        usize::from(self.frame.width).saturating_sub(4)
    }

    /// The box and its shadow, cut to the grid.
    pub fn covers(&self) -> Vec<Cells> {
        let all = self.grid.all();
        (self.rects().into_iter())
            .map(|r| r.intersection(all))
            .collect()
    }

    /// Its texts' rows as laid, in order, those of a run of choices that scrolls every one (the
    /// tests).
    #[cfg(test)]
    pub fn texts(&self) -> Vec<String> {
        (self.placed.iter())
            .flat_map(|p| match p {
                Placed::ChoiceRows { items, .. } => items.iter().map(|(_, p)| p).collect(),
                p => vec![p],
            })
            .filter_map(|p| match p {
                Placed::Text(_, text, _) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Whether it was laid out for an ambiguous-wide terminal ([`layout_in`]).
    pub fn wide(&self) -> bool {
        self.wide
    }

    /// Whether its rows that scroll print whole on the screen it was laid out for: always but in
    /// an ambiguous-wide terminal, whose printer may cut one ([`Wrapped::whole_at`]) — what an
    /// action's dialog asks before it runs (F-wide-cut).
    pub fn scroll_prints_whole(&self) -> bool {
        match &self.wrapped {
            Some((rows, width)) if self.wide => rows.whole_at(*width),
            _ => true,
        }
    }

    /// Its rows that scroll as laid, every one of them (the tests).
    #[cfg(test)]
    pub fn scroll_rows(&self) -> Vec<String> {
        (self.placed.iter())
            .find_map(|p| match p {
                Placed::Scroll { rows, .. } => Some(rows.iter().map(|(t, _)| t.clone())),
                _ => None,
            })
            .map_or_else(Vec::new, Iterator::collect)
    }
}

/// What a dialog's controls hold while it is shown: its field's text, its check box, the first
/// row its rows that scroll show — and every other control's, by the id of its part.
#[derive(Default)]
pub struct Inputs<'a> {
    /// The first field's text, unless [`Inputs::by_id`] names it.
    pub field: Option<&'a mut String>,
    /// The first check box, unless [`Inputs::by_id`] names it.
    pub check: Option<&'a mut bool>,
    pub top: Option<&'a mut usize>,
    /// Each control's state by the id of its part: several fields and check boxes in one
    /// dialog, its rows of choices, its message fields and its lists (X4-kit).
    pub by_id: Vec<(egui::Id, Input<'a>)>,
}

/// A control's state while its dialog is shown ([`Inputs::by_id`]).
#[cfg_attr(not(test), allow(dead_code))] // X4-menu uses `List`; the tests till then.
pub enum Input<'a> {
    /// A field's or a message field's text.
    Text(&'a mut String),
    /// A check box.
    Check(&'a mut bool),
    /// A row of one of several: the chosen choice, if one is.
    One(&'a mut Option<usize>),
    /// A row of any of several: each choice on or off.
    Any(&'a mut [bool]),
    /// A list: where it stands.
    List(&'a mut Bar),
    /// A button that takes the kit's presses (X4-dialogs, F-kit-tab): Space and Enter count once
    /// a press, in the pass's order, as a choice's — never egui's keyboard click, which goes to
    /// the control a Tab reaches in the same pass, a press before the Tab too, and a Space a field
    /// typed. A button no input names keeps egui's click, as the list's dialogs have it.
    Button,
}

/// The text `by_id` gives the part `id`.
fn text_of<'b>(by_id: &'b mut [(egui::Id, Input<'_>)], id: egui::Id) -> Option<&'b mut String> {
    match by_id.iter_mut().find(|(k, _)| *k == id) {
        Some((_, Input::Text(text))) => Some(&mut **text),
        _ => None,
    }
}

/// The check box `by_id` gives the part `id`.
fn check_of<'b>(by_id: &'b mut [(egui::Id, Input<'_>)], id: egui::Id) -> Option<&'b mut bool> {
    match by_id.iter_mut().find(|(k, _)| *k == id) {
        Some((_, Input::Check(on))) => Some(&mut **on),
        _ => None,
    }
}

/// What a pass of a dialog did.
pub struct Shown {
    pub modal: egui::ModalResponse<()>,
    /// The buttons and the check box clicked — Enter or Space on the focused one too; each
    /// choice chosen, each list a row of which was.
    clicked: Vec<egui::Id>,
    /// Each list's rows chosen, in order.
    chosen: Vec<(egui::Id, usize)>,
    /// Its controls (the fields, the check boxes, the choices, the message fields, the lists,
    /// the buttons): the ones that may hold the focus.
    pub controls: Vec<egui::Id>,
}

impl Shown {
    pub fn clicked(&self, id: egui::Id) -> bool {
        self.clicked.contains(&id)
    }

    /// How many times `id` acted this pass (the tests: two presses in one pass are two).
    #[cfg(test)]
    pub fn clicks(&self, id: egui::Id) -> usize {
        self.clicked.iter().filter(|c| **c == id).count()
    }

    /// The rows of the list `id` chosen this pass, in order: a click on one, or Space or Enter
    /// on its bar — each the row the bar was on then.
    pub fn chosen(&self, id: egui::Id) -> Vec<usize> {
        (self.chosen.iter())
            .filter(|(list, _)| *list == id)
            .map(|&(_, row)| row)
            .collect()
    }
}

/// The dialog's frame in `r`: filled black on cyan, its border a double line, `title` centred in
/// the top line with a blank either side — cut as [`cells::frame`] cuts a title, by the cells
/// [`width_in`] gives it (`wide`: as an ambiguous-wide terminal lays it, its blanks the room the
/// printer moves its letters into, before the `═` that ends their run, F-wide-cut).
fn frame(buf: &mut Buffer, r: Cells, title: &str, wide: bool) {
    let pen = Ink::Text.pen();
    cells::fill(buf, r, pen);
    if r.width < 2 || r.height < 2 {
        return;
    }
    let (l, rt, t, b) = (r.left(), r.right() - 1, r.top(), r.bottom() - 1);
    let glyph = |buf: &mut Buffer, x: u16, y: u16, g: &str| {
        cells::put(buf, x, y, g, 1, pen);
    };
    for x in l + 1..rt {
        glyph(buf, x, t, "═");
        glyph(buf, x, b, "═");
    }
    for y in t + 1..b {
        glyph(buf, l, y, "║");
        glyph(buf, rt, y, "║");
    }
    for (x, y, corner) in [(l, t, "╔"), (rt, t, "╗"), (l, b, "╚"), (rt, b, "╝")] {
        glyph(buf, x, y, corner);
    }
    let title = cells::shown_in(title, wide);
    let shown = fit_left_in(&title, usize::from(r.width).saturating_sub(6), wide);
    if !shown.is_empty() {
        let w = width_in(&shown, wide) as u16;
        let x = l + (r.width - w) / 2;
        cells::fill(buf, Cells::new(x - 1, t, w + 2, 1), pen);
        cells::put_in(buf, x, t, &shown, w.into(), pen, wide);
    }
}

/// A button's or a check box's pen: the bar's when it has the focus, the weak colour when off.
fn control_pen(ctx: &egui::Context, id: egui::Id, on: bool) -> Pen {
    let p = chrome::PALETTE;
    if !on {
        Ink::Weak.pen()
    } else if ctx.memory(|m| m.has_focus(id)) {
        Pen::new(p.bar_text, p.bar)
    } else {
        Ink::Text.pen()
    }
}

/// The wheel's rows this pass: three a notch, as the list scrolls (list_cells.rs).
fn wheel_rows(ctx: &egui::Context) -> f32 {
    ctx.input(|i| {
        (i.events.iter())
            .map(|e| match e {
                egui::Event::MouseWheel { unit, delta, .. } => match unit {
                    egui::MouseWheelUnit::Point => -delta.y / CELL.y,
                    _ => -delta.y * 3.0,
                },
                _ => 0.0,
            })
            .sum()
    })
}

/// The scroll bar at cells `bar` (a column: ↑, the track, ↓) of rows that show from `first` of
/// `max_top + 1` places, as egui's scroll area took the pointer: ↑ and ↓ a row, a click on the
/// track a page towards it, the track dragged — the thumb, or anywhere on it — the place under
/// the pointer. Never focusable: Tab's order is the dialog's controls'.
fn scroll_bar_input(
    ui: &mut egui::Ui,
    grid: &Grid,
    bar: Cells,
    id: egui::Id,
    first: usize,
    max_top: usize,
) -> usize {
    let one = |y: u16| grid.rect(Cells::new(bar.x, y, 1, 1));
    let (top_y, end_y) = (bar.y, bar.bottom() - 1);
    let mut first = first;
    if bar.height < 3 {
        return first;
    }
    let up = ui.interact(one(top_y), id.with("scroll-up"), Sense::CLICK);
    let down = ui.interact(one(end_y), id.with("scroll-down"), Sense::CLICK);
    let track_cells = Cells::new(bar.x, top_y + 1, 1, bar.height - 2);
    let track = grid.rect(track_cells);
    let sense = Sense::CLICK | Sense::DRAG;
    let on_track = ui.interact(track, id.with("scroll-track"), sense);
    if up.clicked() {
        first = first.saturating_sub(1);
    }
    if down.clicked() {
        first = (first + 1).min(max_top);
    }
    // The thumb's cell on the track, as `cells::scroll_bar` draws it.
    let room = f32::from(bar.height - 3);
    let thumb = |first: usize| (room * first as f32 / max_top as f32).round();
    let row_of = |p: egui::Pos2| ((p.y - track.top()) / CELL.y).floor().clamp(0.0, room);
    let page = usize::from(bar.height);
    if on_track.dragged() {
        if let Some(p) = on_track.interact_pointer_pos() {
            first = (row_of(p) / room.max(1.0) * max_top as f32).round() as usize;
        }
    } else if on_track.clicked() {
        if let Some(p) = on_track.interact_pointer_pos() {
            let (row, at) = (row_of(p), thumb(first));
            if row < at {
                first = first.saturating_sub(page);
            } else if row > at {
                first = (first + page).min(max_top);
            }
        }
    }
    first.min(max_top)
}

/// Where rows that show from `top` of `max_top + 1` places stand after the pass's wheel — read
/// only `over` them, the pointer over their cells — and their scroll bar in column `bar` (ids
/// under `id`, [`scroll_bar_input`]): the lists', the message fields', the rows that scroll and
/// the runs of choices'.
fn wheel_and_bar(
    ui: &mut egui::Ui,
    grid: &Grid,
    over: bool,
    (bar, id): (Cells, egui::Id),
    top: usize,
    max_top: usize,
) -> usize {
    let mut top = top.min(max_top);
    if over {
        let moved = (top as f32 + wheel_rows(ui.ctx())).round();
        top = moved.clamp(0.0, max_top as f32) as usize;
    }
    if max_top > 0 {
        top = scroll_bar_input(ui, grid, bar, id, top, max_top);
    }
    top.min(max_top)
}

/// The keys a list takes while it has the keyboard.
const LIST_KEYS: [Key; 8] = [
    Key::ArrowUp,
    Key::ArrowDown,
    Key::PageUp,
    Key::PageDown,
    Key::Home,
    Key::End,
    Key::Space,
    Key::Enter,
];

/// The presses of `wanted` (with no modifiers) before the pass's first Tab — or, `after`, after
/// it — taken out of its input, in order; a Space's text with it (egui-winit sends the key and
/// its text in one pass), so no field the keyboard reaches in the pass types it.
fn take_presses(ctx: &egui::Context, wanted: &[Key], after: bool) -> Vec<Key> {
    ctx.input_mut(|i| {
        let (mut out, mut tab, mut typed) = (vec![], false, false);
        i.events.retain(|e| match (e, std::mem::take(&mut typed)) {
            (egui::Event::Text(text), true) if text == " " => false,
            (e, _) => match e {
                egui::Event::Key {
                    key: Key::Tab,
                    pressed: true,
                    ..
                } => {
                    tab = true;
                    true
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if tab == after && wanted.contains(key) && Mods::None.matches(*modifiers) => {
                    out.push(*key);
                    typed = *key == Key::Space;
                    false
                }
                _ => true,
            },
        });
        out
    })
}

/// Whether the pass has a Tab pressed.
fn tab_pressed(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        (i.events.iter()).any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: Key::Tab,
                    pressed: true,
                    ..
                }
            )
        })
    })
}

/// The presses of `wanted` this pass that are the control `id`'s, in order, and its egui
/// interaction (`interact`, which moves the keyboard on a Tab): while it has the keyboard as its
/// turn comes, those before the pass's first Tab; once that Tab gives it the keyboard, those
/// after — unless `after_tab` is false: the pass began on a field, which read the whole pass,
/// those after its Tab too, before the Tab moved the keyboard on. Taken out of the input before
/// egui's own Space and Enter click could see them (one flag a pass, whatever their order and
/// number), so a click the pass reports is the pointer's.
fn presses(
    ctx: &egui::Context,
    id: egui::Id,
    wanted: &[Key],
    after_tab: bool,
    interact: impl FnOnce() -> egui::Response,
) -> (Vec<Key>, egui::Response) {
    let had = ctx.memory(|m| m.has_focus(id));
    let mut keys = if had {
        take_presses(ctx, wanted, false)
    } else {
        vec![]
    };
    let response = interact();
    if after_tab && !had && ctx.memory(|m| m.has_focus(id)) {
        keys.extend(take_presses(ctx, wanted, true));
    }
    (keys, response)
}

/// The presses of Space and Enter that are the control `id`'s ([`presses`]) and its click by the
/// pointer, which gives it the keyboard: how many times it acts this pass.
fn acts(ui: &mut egui::Ui, rect: egui::Rect, id: egui::Id, after_tab: bool) -> usize {
    let ctx = ui.ctx().clone();
    let keys = [Key::Space, Key::Enter];
    let (keys, response) = presses(&ctx, id, &keys, after_tab, || {
        ui.interact(rect, id, Sense::click())
    });
    let mut times = keys.len();
    if response.clicked_by(egui::PointerButton::Primary) {
        times += 1;
        response.request_focus();
    }
    times
}

/// The text `by_id` gives the part `id`, to read.
fn text_value<'b>(by_id: &'b [(egui::Id, Input<'_>)], id: egui::Id) -> Option<&'b str> {
    match by_id.iter().find(|(k, _)| *k == id) {
        Some((_, Input::Text(text))) => Some(text.as_str()),
        _ => None,
    }
}

/// The check box `by_id` gives the part `id`, to read.
fn check_value(by_id: &[(egui::Id, Input<'_>)], id: egui::Id) -> Option<bool> {
    match by_id.iter().find(|(k, _)| *k == id) {
        Some((_, Input::Check(on))) => Some(**on),
        _ => None,
    }
}

/// The list's rows at `cells` of `buf`, from the bar's `top`: a blank, the label, the key at the
/// right and a blank; the bar's row in the bar's colours; ↑ ░ ↓ in column `border` beside them
/// when there are more.
fn list_cells(buf: &mut Buffer, cells: Cells, rows: &[Row], bar: Bar, (border, wide): (u16, bool)) {
    let p = chrome::PALETTE;
    let width = usize::from(cells.width);
    let shown = usize::from(cells.height);
    for (k, row) in rows.iter().enumerate().skip(bar.top).take(shown) {
        count(Work::Drawn, 1);
        let y = cells.y + (k - bar.top) as u16;
        let pen = match k == bar.at {
            true => Pen::new(p.bar_text, p.bar),
            false => Ink::Text.pen(),
        };
        cells::fill(buf, Cells::new(cells.x, y, cells.width, 1), pen);
        let key = width_in(&row.key, wide);
        let room = match key {
            0 => width.saturating_sub(2),
            _ => width.saturating_sub(key + 4),
        };
        // In an ambiguous-wide terminal cut by the cells it lays the label in, so the blanks
        // before the key hold its letters laid in two cells (F-wide-cut), a box line its printer
        // takes for a frame's its stand-in; the key right-aligned by those cells, so the
        // blanks after its letters are its own, before the row's last (F-wide-rest).
        let label = fit_start_in(&cells::shown_in(&row.label, wide), room, wide);
        cells::put_in(buf, cells.x + 1, y, &label, room, pen, wide);
        if key > 0 && key + 2 <= width {
            let at = cells.right() - 1 - key as u16;
            cells::put_in(buf, at, y, &row.key, key, pen, wide);
        }
    }
    let max_top = rows.len().saturating_sub(shown);
    if max_top > 0 {
        let at = bar.top as f32 / max_top as f32;
        cells::scroll_bar(buf, border, cells.y, cells.height, Some(at));
    }
}

/// One pass of the list `list` of `n` rows at cells `at.0` of `grid`, where it stands `bar`: its
/// keys while it has the keyboard ([`presses`], `after_tab` its; a page its rows less one, as the
/// tree's), a click
/// on a row, the wheel over it and its scroll bar at `at.1` (ids under the dialog's `salt`), the
/// rows it shows following the bar when the bar moved. The rows chosen, in order.
#[allow(clippy::too_many_arguments)]
fn list_pass(
    ui: &mut egui::Ui,
    grid: &Grid,
    at: (Cells, Cells),
    list: egui::Id,
    n: usize,
    after_tab: bool,
    bar: &mut Bar,
    salt: egui::Id,
) -> Vec<usize> {
    let ctx = ui.ctx().clone();
    let (cells, column) = at;
    let shown = usize::from(cells.height);
    let rect = grid.rect(cells);
    // While it has the keyboard, its arrows are its own: egui moves the focus by them otherwise.
    let arrows = egui::EventFilter {
        vertical_arrows: true,
        ..Default::default()
    };
    ctx.memory_mut(|m| m.set_focus_lock_filter(list, arrows));
    let interact = || ui.interact(rect, list, Sense::click());
    let (keys, response) = presses(&ctx, list, &LIST_KEYS, after_tab, interact);
    let (last, page) = (n.saturating_sub(1), shown.saturating_sub(1).max(1));
    bar.at = bar.at.min(last);
    let (mut chosen, mut moved, mut arrow) = (vec![], false, false);
    for key in keys {
        let to = match key {
            Key::ArrowUp => bar.at.saturating_sub(1),
            Key::ArrowDown => (bar.at + 1).min(last),
            Key::PageUp => bar.at.saturating_sub(page),
            Key::PageDown => (bar.at + page).min(last),
            Key::Home => 0,
            Key::End => last,
            // Space, Enter.
            _ => {
                if n > 0 {
                    chosen.push(bar.at);
                }
                continue;
            }
        };
        arrow |= matches!(key, Key::ArrowUp | Key::ArrowDown);
        (bar.at, moved) = (to, true);
    }
    if response.clicked_by(egui::PointerButton::Primary) {
        let row = (response.interact_pointer_pos())
            .map(|p| ((p.y - rect.top()) / CELL.y).floor().max(0.0) as usize);
        if let Some(k) = row.map(|r| bar.top + r).filter(|k| *k < n) {
            (bar.at, moved) = (k, true);
            chosen.push(k);
        }
        response.request_focus();
    }
    // egui read this pass's arrow as a move of the focus before the list could keep it (its
    // first pass with the keyboard): no move. A Tab's is egui's.
    if arrow && !tab_pressed(&ctx) {
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    let max_top = n.saturating_sub(shown);
    if moved && bar.at < bar.top {
        bar.top = bar.at;
    } else if moved && bar.at >= bar.top + shown {
        bar.top = bar.at + 1 - shown;
    }
    let over = ui.rect_contains_pointer(rect);
    let at = (column, salt.with(list));
    bar.top = wheel_and_bar(ui, grid, over, at, bar.top, max_top);
    chosen
}

/// A text's row at `at` in the box `frame` of `buf`, in `pen`, and the blanks after it to the
/// box's inside right in its pen too: one run, which a terminal that lays a glyph of ambiguous
/// width in two cells moves into them (10 §10) where the frame's colours would have cut it (a
/// hint's `·`, a note's `—`).
fn text_cells(buf: &mut Buffer, frame: Cells, at: Position, text: &str, pen: Pen) {
    let room = usize::from(frame.right().saturating_sub(at.x + 2));
    let row = Cells::new(at.x, at.y, room as u16, 1);
    cells::fill(buf, row, pen);
    cells::put(buf, at.x, at.y, text, room, pen);
}

/// Whether `row`, a text's row in `ink` at the left of a box `width` cells inside, prints whole in
/// an ambiguous-wide terminal: drawn as [`show`] draws it — the frame, its margins, the row and
/// the blanks after it — and asked of that terminal's printer ([`term::prints_whole`]), which
/// cuts a run whose letters laid in two cells find no blank after them (F-wide-cut).
pub fn prints_whole(row: &str, ink: Ink, width: usize) -> bool {
    let frame = Cells::new(0, 0, u16::try_from(width + 4).unwrap_or(u16::MAX), 3);
    let mut buf = Buffer::empty(frame);
    self::frame(&mut buf, frame, "", true);
    text_cells(&mut buf, frame, Position::new(2, 1), row, ink.pen());
    term::prints_whole(&buf, 1)
}

/// [`prints_whole`] for a row as [`show`] draws a box's texts and rows that scroll there: a box
/// line its printer takes for a frame's as the stand-in it sends ([`cells::shown_in`],
/// F-wide-rest). The line of what is lost is judged as written ([`prints_whole`]): Run is on only
/// where the printer lays the text itself whole.
pub fn prints_whole_shown(row: &str, ink: Ink, width: usize) -> bool {
    prints_whole(&cells::shown_in(row, true), ink, width)
}

/// Where each part's state is in [`Inputs::by_id`], by its id (the first where two share one):
/// made once a pass, so a row of choices' state is found without walking the others' — a restore
/// has a row per entry.
type ById = egui::IdMap<usize>;

fn by_id_index(by_id: &[(egui::Id, Input<'_>)]) -> ById {
    let mut index = ById::default();
    for (i, (id, _)) in by_id.iter().enumerate() {
        count(Work::Looked, 1);
        index.entry(*id).or_insert(i);
    }
    index
}

/// The state `by_id` gives the part `row`, through `index`.
fn input_of<'b, 'a>(
    by_id: &'b [(egui::Id, Input<'a>)],
    index: &ById,
    row: egui::Id,
) -> Option<&'b Input<'a>> {
    count(Work::Looked, 1);
    let at = index.get(&row).and_then(|&i| by_id.get(i));
    at.map(|(_, input)| input)
}

/// Choice `k` of the row of choices `row` chosen, in the state `by_id` gives the row (through
/// `index`): the one of several, or — `many` — turned on or off.
fn choose(
    (by_id, index): (&mut [(egui::Id, Input<'_>)], &ById),
    row: egui::Id,
    k: usize,
    many: bool,
) {
    count(Work::Looked, 1);
    match index.get(&row).and_then(|&i| by_id.get_mut(i)) {
        Some((_, Input::One(which))) if !many => **which = Some(k),
        Some((_, Input::Any(on))) if many => {
            if let Some(on) = on.get_mut(k) {
                *on = !*on;
            }
        }
        _ => {}
    }
}

/// The choice `choice` (a [`Placed::Choice`]) at cells `at` of `buf`, its mark as `by_id` holds
/// it — `(•)` the chosen one of several, `[X]` one on of any of several — in the focus's colours
/// while it has the keyboard.
fn choice_cells(
    ctx: &egui::Context,
    buf: &mut Buffer,
    (by_id, index): (&[(egui::Id, Input<'_>)], &ById),
    choice: &Placed,
    (at, wide): (Cells, bool),
) {
    let Placed::Choice {
        word, row, k, many, ..
    } = choice
    else {
        return;
    };
    let on = match input_of(by_id, index, *row) {
        Some(Input::One(which)) => **which == Some(*k),
        Some(Input::Any(on)) => on.get(*k).copied().unwrap_or(false),
        _ => false,
    };
    // `•` is of ambiguous width: §10's `.` where a terminal draws it in two.
    let dot = if cells::ambiguous_wide(ctx) {
        "."
    } else {
        "•"
    };
    let shown = match (*many, on) {
        (true, true) => format!("[X] {word}"),
        (true, false) => format!("[ ] {word}"),
        (false, true) => format!("({dot}) {word}"),
        (false, false) => format!("( ) {word}"),
    };
    let pen = control_pen(ctx, choice_id(*row, *k), true);
    control_cells(buf, at, &shown, pen, wide);
}

/// A control's text (a choice, a check box, a button) in its cells `at`, in `pen`: in an
/// ambiguous-wide terminal (`wide`) its cells after the text in its pen too — one run with it,
/// which that terminal's printer moves its letters laid in two cells into ([`choice_places`],
/// F-wide-cut) — a box line the printer takes for a frame's its stand-in, and one wider than
/// its cells (a choice wider than its row) cut to them as that terminal lays it, with "…"
/// (F-wide-rest); else the text alone, clipped to its cells, as ever.
fn control_cells(buf: &mut Buffer, at: Cells, text: &str, pen: Pen, wide: bool) {
    if !wide {
        cells::put(buf, at.x, at.y, text, at.width.into(), pen);
        return;
    }
    cells::fill(buf, at, pen);
    let shown = fit_start_in(&cells::shown_in(text, true), at.width.into(), true);
    cells::put_in(buf, at.x, at.y, &shown, at.width.into(), pen, true);
}

/// Where a run of choices that scrolls stood as a pass painted it: the first of its rows it
/// showed, the cells it showed them in, how many rows it had and what its choices were (their
/// print, [`Placed::ChoiceRows`]). What the screen showed of the run is all four, so after a
/// resize, a change of the box or other choices in the same places, nothing acts on the run until
/// the screen has shown it as it stands (review round 1, L-c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Painted {
    top: usize,
    cells: Cells,
    rows: usize,
    print: u64,
}

/// What a run of choices that scrolls keeps between passes: the first of its rows it shows, the
/// pass it was last laid in — one not laid in the pass before (opened again, or standing whole
/// since) starts at its top — the choice that had the keyboard (its id and its place among the
/// run's choices), what else had it (none of the run's: no choice of it is looked for again
/// while that keeps it), and where it stood on the screen ([`cells::OnScreen`]: the last pass
/// that reached it, the terminal printing none while input waits).
#[derive(Debug, Clone, Default)]
struct RunView {
    top: usize,
    laid: Option<u64>,
    focus: Option<(egui::Id, usize)>,
    elsewhere: Option<egui::Id>,
    screen: cells::OnScreen<Painted>,
    /// The choice the screen showed under the pointer's last press: a click acts only on that one.
    pressed: Option<egui::Id>,
}

/// The keys a choice of a run that scrolls takes while it has the keyboard: Space and Enter, and
/// ↑ ↓, which move the keyboard to the choice above it or under it.
const RUN_KEYS: [Key; 4] = [Key::Space, Key::Enter, Key::ArrowUp, Key::ArrowDown];

/// A choice of a run that scrolls: its row of choices, its place there, whether that row is of
/// any of several, its row in the run and its cells there (on row 0).
#[derive(Debug, Clone)]
struct Member {
    row: egui::Id,
    k: usize,
    many: bool,
    line: usize,
    cells: Cells,
}

impl Member {
    fn id(&self) -> egui::Id {
        choice_id(self.row, self.k)
    }

    /// Twice the column of its middle: across, in whole numbers.
    fn across(&self) -> i32 {
        2 * i32::from(self.cells.x) + i32::from(self.cells.width)
    }
}

/// The choices of `all` (in the order of their rows) on rows `lines`, as places in `all`.
fn on_lines(all: &[Member], lines: Range<usize>) -> Range<usize> {
    all.partition_point(|c| c.line < lines.start)..all.partition_point(|c| c.line < lines.end)
}

/// The choice in row `line` of `all` nearest across to `across` (the first of two as near).
fn nearest(all: &[Member], line: usize, across: i32) -> Option<usize> {
    on_lines(all, line..line + 1).min_by_key(|&j| (all[j].across() - across).abs())
}

/// The choice ↑ (`up`) or ↓ gives the keyboard to from choice `m` of `all`: in the nearest row
/// above or under it that has one, the nearest across; none past the run's first or last row.
fn step(all: &[Member], m: usize, up: bool) -> Option<usize> {
    let line = all[m].line;
    let row = match up {
        true => all[..m].iter().rev().map(|c| c.line).find(|&r| r < line),
        false => all[m..].iter().map(|c| c.line).find(|&r| r > line),
    }?;
    nearest(all, row, all[m].across())
}

/// One pass of a run of choices that scrolls — `all` its choices, `at.0` the cells it shows of
/// its rows, `at.1` its scroll bar's column, `run.0` the key it keeps where it stands by and
/// `run.1` its rows: the first of them it shows, after this pass.
///
/// - **Controls.** The choices it shows, the one before and after them, its first and last and the
///   one with the keyboard are controls, in order — so Tab goes through every choice, the rows
///   following it, and a pass costs the rows it shows, not the run's length. One the screen
///   shows has its cells for egui's arrows; any other no cells.
/// - **What acts.** Only a choice the screen shows (the last pass that reached it,
///   [`cells::OnScreen`]), and only while the run stands where it stood then — not after a resize
///   or a change of the box, until the screen has shown it again. Space or Enter on a choice the
///   screen does not show is dropped, and the rows then show it. A click is one control over the
///   run's cells, its choice the one the screen showed under the pointer: egui gives a click to
///   the widget its rects of the pass before had there, and the rows may have moved since.
/// - **Keys.** ↑ ↓ move the keyboard ([`step`]); past the run's first or last row they leave it as
///   egui moves the keyboard.
/// - **Following.** The rows follow the keyboard's choice — with the texts under it, a restore
///   entry's notes, as many as fit, when the keyboard has just come to it — then take the wheel
///   over them and their scroll bar; scrolled away from it, the keyboard goes to the nearest
///   choice they show, or — none — leaves the run, so the choice with the keyboard is always one
///   drawn.
#[allow(clippy::too_many_arguments)]
fn choice_rows_pass(
    ui: &mut egui::Ui,
    grid: &Grid,
    at: (Cells, Cells),
    run: (egui::Id, usize, u64),
    all: &[Member],
    after_tab: bool,
    (by_id, index): (&mut [(egui::Id, Input<'_>)], &ById),
    (clicked, controls): (&mut Vec<egui::Id>, &mut Vec<egui::Id>),
) -> usize {
    let ctx = ui.ctx().clone();
    let ((cells, column), (key, rows, print)) = (at, run);
    let shown = usize::from(cells.height);
    let max_top = rows.saturating_sub(shown);
    let view_id = key.with("sopen-choice-rows");
    let now = ctx.cumulative_pass_nr();
    let mut view: RunView = ctx.data(|d| d.get_temp(view_id)).unwrap_or_default();
    if view.laid.is_none_or(|pass| pass + 1 < now) {
        view = RunView::default();
    }
    let first = view.top.min(max_top);
    // What the screen shows of the run — the owner's view as they pressed this pass's keys —
    // while it stands where it stood then.
    let here = |top: usize| Painted {
        top,
        cells,
        rows,
        print,
    };
    let seen = (view.screen.start(&ctx).copied())
        .filter(|p| *p == here(p.top))
        .map(|p| p.top);
    // A choice's cells on the screen when the rows show from `top`, if they show it there.
    let screen = |c: &Member, top: usize| {
        let row = (c.line >= top)
            .then(|| c.line - top)
            .filter(|r| *r < shown)?;
        let y = cells.y + u16::try_from(row).ok()?;
        let at = Cells::new(c.cells.x, y, c.cells.width, 1);
        (!at.intersection(grid.all()).is_empty()).then_some(at)
    };
    let drawn = |c: &Member| seen.and_then(|t| screen(c, t)).is_some();
    // The choice with the keyboard: the one kept, else found among the run's — a focus asked for
    // from outside the run, looked for once: not while what had it last pass, none of the run's,
    // still has it.
    let focus = ctx.memory(|m| m.focused());
    let kept = (view.focus)
        .filter(|(id, j)| Some(*id) == focus && all.get(*j).is_some_and(|c| c.id() == *id));
    let had = match kept {
        Some((_, j)) => Some(j),
        None if focus.is_none() || focus == view.elsewhere => None,
        None => focus.and_then(|f| all.iter().position(|c| c.id() == f)),
    };
    // The controls this pass, in order (see the notes).
    let laid = seen.unwrap_or(first);
    let shows = on_lines(all, laid..laid + shown);
    let mut these: Vec<usize> = shows.clone().collect();
    these.extend(
        [Some(0), all.len().checked_sub(1), had]
            .into_iter()
            .flatten(),
    );
    these.extend(shows.start.checked_sub(1));
    these.extend(Some(shows.end).filter(|&j| j < all.len()));
    // The ones before and after the keyboard's, wherever it is: Tab and Shift+Tab reach them in
    // a burst the terminal never printed, the keyboard far from the rows it showed.
    if let Some(j) = had {
        these.extend(j.checked_sub(1));
        these.extend(Some(j + 1).filter(|&j| j < all.len()));
    }
    these.sort_unstable();
    these.dedup();
    let (mut moved, mut arrow) = (None, false);
    let mut keyboard = had;
    for &m in &these {
        count(Work::Controls, 1);
        let member = &all[m];
        let cid = member.id();
        let interact = || match screen(member, laid) {
            Some(at) => ui.interact(grid.rect(at), cid, Sense::focusable_noninteractive()),
            None => ui.interact(egui::Rect::NOTHING, cid, Sense::focusable_noninteractive()),
        };
        let (keys, _) = presses(&ctx, cid, &RUN_KEYS, after_tab, interact);
        if ctx.memory(|mem| mem.has_focus(cid)) {
            keyboard = Some(m);
        }
        // Where the keys take the keyboard: a choice of the run, or — `edge` — out of it.
        let (mut to, mut edge) = (m, None);
        for key in keys {
            match key {
                Key::ArrowUp | Key::ArrowDown => {
                    arrow = true;
                    let up = key == Key::ArrowUp;
                    match step(all, to, up) {
                        Some(next) => (to, edge) = (next, None),
                        None if up => edge = Some(egui::FocusDirection::Up),
                        None => edge = Some(egui::FocusDirection::Down),
                    }
                }
                // Space, Enter: the choice the keyboard is on, if the screen shows it.
                _ if drawn(&all[to]) => {
                    let c = &all[to];
                    clicked.push(c.id());
                    choose((by_id, index), c.row, c.k, c.many);
                }
                _ => {}
            }
        }
        if to != m || edge.is_some() {
            moved = Some((cid, to, edge));
        }
        controls.push(cid);
    }
    // A click: one control over the run's cells, on top of its choices, its choice the one the
    // screen showed under the pointer — at its press and at its release alike (L-b).
    let under = |p: egui::Pos2| {
        let x = ((p.x - grid.origin.x) / CELL.x).floor().max(0.0) as u16;
        let y = ((p.y - grid.origin.y) / CELL.y).floor().max(0.0) as u16;
        let line = seen.filter(|_| y >= cells.y)? + usize::from(y - cells.y);
        on_lines(all, line..line + 1).find(|&j| {
            let c = &all[j];
            drawn(c) && (c.cells.x..c.cells.x + c.cells.width).contains(&x)
        })
    };
    let area = ui.interact(grid.rect(cells), key.with("sopen-run-click"), Sense::CLICK);
    let press = ctx.input(|i| {
        (i.events.iter().rev()).find_map(|e| match e {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            _ => None,
        })
    });
    if let Some(p) = press {
        view.pressed = under(p).map(|j| all[j].id());
    }
    if area.clicked_by(egui::PointerButton::Primary) {
        let at = area.interact_pointer_pos().and_then(under);
        let pressed = view.pressed.take();
        if let Some(j) = at.filter(|&j| Some(all[j].id()) == pressed) {
            let c = &all[j];
            clicked.push(c.id());
            choose((by_id, index), c.row, c.k, c.many);
            ctx.memory_mut(|m| m.request_focus(c.id()));
            keyboard = Some(j);
        }
    }
    // egui read this pass's arrow as a move of the focus before the run could keep it — a choice's
    // first pass with the keyboard, which egui's lock on the arrows waits a pass for (two arrows
    // in passes back to back, as a terminal sends them): no move. A Tab's is egui's.
    if arrow && !tab_pressed(&ctx) {
        ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    // ↑ ↓ moved the keyboard — or, past the run's edge, egui moves it out — unless a Tab in the
    // pass took it on from there.
    let moved = moved.filter(|(from, ..)| ctx.memory(|m| m.has_focus(*from)));
    if let Some((_, to, edge)) = moved {
        match edge {
            Some(out) => ctx.memory_mut(|m| m.move_focus(out)),
            None => {
                ctx.memory_mut(|m| m.request_focus(all[to].id()));
                keyboard = Some(to);
            }
        }
    }
    let focused = keyboard.filter(|&j| ctx.memory(|m| m.has_focus(all[j].id())));
    // A choice's rows in the run: its own and the last of the texts under it, before the next
    // row of choices (a restore entry and its notes).
    let group = |f: usize| {
        let row = all[f].line;
        let next = all[f..].iter().map(|c| c.line).find(|&r| r > row);
        (row, next.unwrap_or(rows) - 1)
    };
    // The rows follow the keyboard's choice: a Tab's, ↑ ↓'s, a click's, a Shift+Tab's of the pass
    // before; one the keyboard has just come to with the texts under it, as many as fit.
    let mut top = first;
    if let Some(f) = focused {
        let (row, end) = group(f);
        if row < top {
            top = row;
        } else if row >= top + shown {
            top = row + 1 - shown;
        }
        let new = view.focus.is_none_or(|(id, _)| id != all[f].id());
        if new && end >= top + shown {
            top = (end + 1 - shown).min(row);
        }
    }
    let over = ui.rect_contains_pointer(grid.rect(cells));
    let top = wheel_and_bar(ui, grid, over, (column, key), top, max_top);
    // Scrolled away from the keyboard's choice: the keyboard goes to the nearest one shown.
    let mut focused = focused;
    if let Some(f) = focused.filter(|&f| !(top..top + shown).contains(&all[f].line)) {
        // The first row shown with a choice when the rows went down past it, else the last.
        let window = on_lines(all, top..top + shown);
        let near = match (window.is_empty(), all[f].line < top) {
            (true, _) => None,
            (false, true) => Some(all[window.start].line),
            (false, false) => Some(all[window.end - 1].line),
        };
        focused = near.and_then(|line| nearest(all, line, all[f].across()));
        match focused {
            Some(j) => ctx.memory_mut(|m| m.request_focus(all[j].id())),
            None => ctx.memory_mut(|m| m.surrender_focus(all[f].id())),
        }
    }
    // The choice the run leaves the keyboard on — ↑ ↓'s, the wheel's — is a control of this very
    // pass, with a widget for egui: a dialog that keeps the keyboard among its controls (the
    // filters) never takes it back.
    if let Some(f) = focused.filter(|f| these.binary_search(f).is_err()) {
        count(Work::Controls, 1);
        let c = &all[f];
        let at = screen(c, top).map_or(egui::Rect::NOTHING, |at| grid.rect(at));
        ui.interact(at, c.id(), Sense::focusable_noninteractive());
        controls.push(c.id());
    }
    // While one of its choices has the keyboard, ↑ ↓ are the run's: egui moves the focus by them
    // otherwise.
    if let Some(f) = focused {
        let arrows = egui::EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ctx.memory_mut(|m| m.set_focus_lock_filter(all[f].id(), arrows));
    }
    (view.top, view.laid) = (top, Some(now));
    view.focus = focused.map(|f| (all[f].id(), f));
    view.elsewhere = ctx.memory(|m| m.focused()).filter(|_| focused.is_none());
    view.screen.painted(here(top));
    ctx.data_mut(|d| d.insert_temp(view_id, view));
    top
}

/// Shows `layout` as a modal `id` at its cells for one pass: one buffer of cells — the shadow,
/// the frame, the texts — and each control an egui interaction at its cells, in the order of the
/// parts (Tab's order); the fields' engines at their cells; the wheel over the box and the scroll
/// bar ([`scroll_bar_input`]) scroll its rows — over a list, a message field or a run of choices
/// that scrolls ([`choice_rows_pass`]), those.
/// Painted once every control has had its say, so the focus it shows is this pass's.
pub fn show(ctx: &egui::Context, id: egui::Id, layout: &Layout, inputs: Inputs) -> Shown {
    let Inputs {
        mut field,
        mut check,
        mut top,
        mut by_id,
    } = inputs;
    let index = by_id_index(&by_id);
    // The first field and check box `by_id` does not name take `field` and `check`.
    let named = |id: egui::Id| by_id.iter().any(|(k, _)| *k == id);
    let first_field = (layout.placed.iter()).find_map(|p| match p {
        Placed::Field(_, id) if !named(*id) => Some(*id),
        _ => None,
    });
    let first_check = (layout.placed.iter()).find_map(|p| match p {
        Placed::Check(_, _, id) if !named(*id) => Some(*id),
        _ => None,
    });
    // The check boxes and buttons `by_id` names: the kit's presses are theirs; the others keep
    // egui's click.
    let named_checks: Vec<egui::Id> = (layout.placed.iter())
        .filter_map(|p| match p {
            Placed::Check(_, _, id) if named(*id) => Some(*id),
            _ => None,
        })
        .collect();
    let named_buttons: Vec<egui::Id> = (layout.placed.iter())
        .filter_map(|p| match p {
            Placed::Button(_, b) if named(b.id) => Some(b.id),
            _ => None,
        })
        .collect();
    // A pass that began on a field or a message field: that field read all of it, the presses
    // after a Tab too, so no control the Tab reaches takes them again.
    let began = ctx.memory(|m| m.focused());
    let after_tab = !(layout.placed.iter()).any(|p| match p {
        Placed::Field(_, id) | Placed::Message(_, id) => Some(*id) == began,
        _ => false,
    });
    // The lists', message fields' and runs of choices' cells: the wheel over them is theirs.
    let own_wheel: Vec<Cells> = (layout.placed.iter())
        .filter_map(|p| match p {
            Placed::Message(cells, _)
            | Placed::List { cells, .. }
            | Placed::ChoiceRows { cells, .. } => Some(*cells),
            _ => None,
        })
        .collect();
    let grid = layout.grid;
    // The box, cut to the grid: on a grid too small for it, nothing of it stands outside.
    let body = grid.rect(layout.frame.intersection(grid.all()));
    let at = body.min - ctx.content_rect().min;
    let area = egui::Modal::default_area(id)
        .anchor(egui::Align2::LEFT_TOP, at)
        .fade_in(false)
        .constrain(false);
    let mut clicked = vec![];
    let mut chosen = vec![];
    let mut controls = vec![];
    let modal = egui::Modal::new(id)
        .area(area)
        .frame(egui::Frame::NONE)
        .backdrop_color(Color32::TRANSPARENT)
        .show(ctx, |ui| {
            ui.allocate_rect(body, Sense::hover());
            let [frame_cells, right, under] = layout.rects();
            let area = frame_cells.union(right).union(under);
            let mut buf = Buffer::empty(area.intersection(grid.all()));
            shadow(&mut buf, frame_cells);
            frame(&mut buf, frame_cells, &layout.title, layout.wide);
            // The box's right border: a list's or a message field's scroll bar stands there.
            let border = frame_cells.right() - 1;
            let mut fields_at = vec![];
            let mut messages_at = vec![];
            let mut lists_at = vec![];
            // Each run of choices that scrolls: the first of its rows it shows this pass.
            let mut runs_at = vec![];
            // A control's cells on the grid: one with none there (a grid smaller than the dialog)
            // is not there to click, nor its field to hold the keyboard.
            let visible = |c: &Cells| Some(c.intersection(grid.all())).filter(|v| !v.is_empty());
            for placed in &layout.placed {
                match placed {
                    Placed::Text(at, text, pen) => {
                        text_cells(&mut buf, frame_cells, *at, text, *pen)
                    }
                    Placed::Held(cells, id) => {
                        if let Some(cells) = visible(cells) {
                            let sense = Sense::focusable_noninteractive();
                            ui.interact(grid.rect(cells), *id, sense);
                        }
                    }
                    Placed::Field(cells, id) => {
                        let text = match Some(*id) == first_field {
                            true => field.as_deref_mut(),
                            false => text_of(&mut by_id, *id),
                        };
                        if let (Some(text), Some(cells)) = (text, visible(cells)) {
                            self::field(ui, &grid, cells, *id, text, |e| e);
                            controls.push(*id);
                            fields_at.push((cells, *id));
                        }
                    }
                    Placed::Check(cells, _, id) => {
                        let Some(cells) = visible(cells) else {
                            continue;
                        };
                        // A check box `by_id` names: the kit's presses, as a choice's; the others
                        // (the first, which `Inputs::check` holds) egui's click, as the list's
                        // dialogs have it.
                        let rect = grid.rect(cells);
                        let times = match named_checks.contains(id) {
                            true => acts(ui, rect, *id, after_tab),
                            false => usize::from(ui.interact(rect, *id, Sense::click()).clicked()),
                        };
                        for _ in 0..times {
                            clicked.push(*id);
                            let on = match Some(*id) == first_check {
                                true => check.as_deref_mut(),
                                false => check_of(&mut by_id, *id),
                            };
                            if let Some(on) = on {
                                *on = !*on;
                            }
                        }
                        controls.push(*id);
                    }
                    Placed::Button(cells, b) => {
                        let Some(cells) = visible(cells) else {
                            continue;
                        };
                        let rect = grid.rect(cells);
                        let times = match (b.on, named_buttons.contains(&b.id)) {
                            (true, true) => acts(ui, rect, b.id, after_tab),
                            (true, false) => {
                                usize::from(ui.interact(rect, b.id, Sense::click()).clicked())
                            }
                            (false, _) => {
                                ui.interact(rect, b.id, Sense::hover());
                                0
                            }
                        };
                        clicked.extend(std::iter::repeat_n(b.id, times));
                        controls.push(b.id);
                    }
                    Placed::Scroll { .. } => {}
                    Placed::Choice {
                        cells,
                        row,
                        k,
                        many,
                        ..
                    } => {
                        let Some(cells) = visible(cells) else {
                            continue;
                        };
                        let cid = choice_id(*row, *k);
                        for _ in 0..acts(ui, grid.rect(cells), cid, after_tab) {
                            clicked.push(cid);
                            choose((&mut by_id, &index), *row, *k, *many);
                        }
                        controls.push(cid);
                    }
                    Placed::ChoiceRows {
                        cells,
                        rows,
                        id: run,
                        members,
                        print,
                        ..
                    } => {
                        let column = Cells::new(border, cells.y, 1, cells.height);
                        let top = choice_rows_pass(
                            ui,
                            &grid,
                            (*cells, column),
                            (id.with(*run), *rows, *print),
                            members,
                            after_tab,
                            (&mut by_id, &index),
                            (&mut clicked, &mut controls),
                        );
                        runs_at.push(top);
                    }
                    Placed::Message(cells, mid) => {
                        let (Some(text), Some(cells)) = (text_of(&mut by_id, *mid), visible(cells))
                        else {
                            continue;
                        };
                        message(ui, &grid, cells, *mid, text);
                        let mut view = MessageView::load(ctx, *mid);
                        let max_top = view.rows.saturating_sub(usize::from(cells.height));
                        let over = ui.rect_contains_pointer(grid.rect(cells));
                        let bar = (Cells::new(border, cells.y, 1, cells.height), id.with(*mid));
                        view.top = wheel_and_bar(ui, &grid, over, bar, view.top, max_top);
                        view.store(ctx, *mid);
                        controls.push(*mid);
                        messages_at.push((cells, *mid));
                    }
                    Placed::List {
                        cells,
                        rows,
                        id: list,
                    } => {
                        let Some(cells) = visible(cells) else {
                            continue;
                        };
                        let mut own = Bar::default();
                        let bar = match by_id.iter_mut().find(|(k, _)| k == list) {
                            Some((_, Input::List(bar))) => &mut **bar,
                            _ => &mut own,
                        };
                        let column = Cells::new(border, cells.y, 1, cells.height);
                        let at = (cells, column);
                        let n = rows.all.len();
                        for row in list_pass(ui, &grid, at, *list, n, after_tab, bar, id) {
                            chosen.push((*list, row));
                            clicked.push(*list);
                        }
                        controls.push(*list);
                        lists_at.push((cells, rows, *bar));
                    }
                }
            }
            // What the controls show, now that the focus is this pass's.
            let ctx = ui.ctx().clone();
            for placed in &layout.placed {
                match placed {
                    Placed::Check(cells, label, id) => {
                        let on = match Some(*id) == first_check {
                            true => check.as_deref().copied(),
                            false => check_value(&by_id, *id),
                        };
                        let on = on.unwrap_or(false);
                        let shown = format!("[{}] {label}", if on { "X" } else { " " });
                        let pen = control_pen(&ctx, *id, true);
                        control_cells(&mut buf, *cells, &shown, pen, layout.wide);
                    }
                    Placed::Button(cells, b) => {
                        let pen = control_pen(&ctx, b.id, b.on);
                        let shown = format!("[ {} ]", b.label);
                        control_cells(&mut buf, *cells, &shown, pen, layout.wide);
                    }
                    Placed::Scroll {
                        cells,
                        rows,
                        top: laid,
                    } => {
                        let rows: &[(String, Ink)] = rows;
                        let max_top = rows.len().saturating_sub(usize::from(cells.height));
                        let first = top.as_deref().copied().unwrap_or(*laid);
                        let theirs =
                            (own_wheel.iter()).any(|c| ui.rect_contains_pointer(grid.rect(*c)));
                        let over = ui.rect_contains_pointer(body) && !theirs;
                        let bar = (Cells::new(border, cells.y, 1, cells.height), id);
                        let first = wheel_and_bar(ui, &grid, over, bar, first, max_top);
                        if let Some(top) = top.as_deref_mut() {
                            *top = first;
                        }
                        // Only the rows it shows are walked: `first` is at most `max_top`.
                        let shown = rows[first..].iter().take(cells.height.into());
                        for (k, (text, ink)) in shown.enumerate() {
                            count(Work::Drawn, 1);
                            let y = cells.y + k as u16;
                            let pen = ink.pen();
                            // In an ambiguous-wide terminal as `text_cells` draws a text's row —
                            // the blanks after it in its pen, which its letters laid in two cells
                            // move into — the very draw `prints_whole` asks the printer of.
                            // A box line its printer takes for a frame's as its stand-in there
                            // (F-wide-rest), as `prints_whole_shown` judges the row.
                            let at = Position::new(cells.x, y);
                            if layout.wide {
                                let text = cells::shown_in(text, true);
                                text_cells(&mut buf, frame_cells, at, &text, pen);
                            } else {
                                cells::put(&mut buf, at.x, y, text, cells.width.into(), pen);
                            }
                        }
                        if max_top > 0 {
                            let at = first as f32 / max_top as f32;
                            cells::scroll_bar(&mut buf, border, cells.y, cells.height, Some(at));
                        }
                    }
                    Placed::Choice { cells, .. } => choice_cells(
                        &ctx,
                        &mut buf,
                        (&by_id, &index),
                        placed,
                        (*cells, layout.wide),
                    ),
                    Placed::ChoiceRows {
                        cells, rows, items, ..
                    } => {
                        let top = runs_at.remove(0);
                        let end = top + usize::from(cells.height);
                        // Only the items it shows are walked (they are in the order of their
                        // rows), each on the row of the cells it shows on.
                        let from = items.partition_point(|(l, _)| *l < top);
                        let to = items.partition_point(|(l, _)| *l < end);
                        for (line, item) in &items[from..to] {
                            count(Work::Drawn, 1);
                            let y = cells.y + u16::try_from(line - top).unwrap_or(u16::MAX);
                            match item {
                                Placed::Text(at, text, pen) => {
                                    let at = Position::new(at.x, y);
                                    text_cells(&mut buf, frame_cells, at, text, *pen);
                                }
                                Placed::Choice { cells: c, .. } => {
                                    let c = Cells::new(c.x, y, c.width, c.height);
                                    let at = (c, layout.wide);
                                    choice_cells(&ctx, &mut buf, (&by_id, &index), item, at);
                                }
                                _ => {}
                            }
                        }
                        let max_top = rows.saturating_sub(usize::from(cells.height));
                        if max_top > 0 {
                            let at = top as f32 / max_top as f32;
                            cells::scroll_bar(&mut buf, border, cells.y, cells.height, Some(at));
                        }
                    }
                    _ => {}
                }
            }
            for (cells, rows, bar) in lists_at {
                list_cells(&mut buf, cells, rows.rows(), bar, (border, layout.wide));
            }
            let mut caret = None;
            for (cells, fid) in fields_at {
                let text = match Some(fid) == first_field {
                    true => field.as_deref().map(String::as_str),
                    false => text_value(&by_id, fid),
                };
                if let Some(text) = text {
                    let focused = ctx.memory(|m| m.has_focus(fid));
                    caret = field_cells(&ctx, &mut buf, cells, fid, text, focused).or(caret);
                }
            }
            for (cells, mid) in messages_at {
                let Some(text) = text_value(&by_id, mid) else {
                    continue;
                };
                let focused = ctx.memory(|m| m.has_focus(mid));
                caret = message_cells(&ctx, &mut buf, cells, mid, text, focused).or(caret);
                let view = MessageView::load(&ctx, mid);
                let max_top = view.rows.saturating_sub(usize::from(cells.height));
                if max_top > 0 {
                    let at = view.top as f32 / max_top as f32;
                    cells::scroll_bar(&mut buf, border, cells.y, cells.height, Some(at));
                }
            }
            let painter = ctx.layer_painter(ui.layer_id());
            let painter = painter.with_clip_rect(grid.rect(grid.all()));
            cells::paint(&painter, grid.origin, &buf, caret);
        });
    Shown {
        modal,
        clicked,
        chosen,
        controls,
    }
}

/// What a message field keeps between passes: the first row it shows, how many rows its text
/// takes, its caret's row and cell as egui's galley puts it (while it has the keyboard), the
/// caret's character and the revision of its rows ([`Laid`]) when last seen — a change, in the
/// text or the room, scrolls to the caret — and the pass it was last laid in.
#[derive(Debug, Clone, Copy, Default)]
struct MessageView {
    top: usize,
    rows: usize,
    caret: Option<(usize, usize)>,
    seen: Option<(usize, u64)>,
    laid: Option<u64>,
}

impl MessageView {
    fn id(field: egui::Id) -> egui::Id {
        field.with("sopen-message-view")
    }

    fn load(ctx: &egui::Context, field: egui::Id) -> Self {
        ctx.data(|d| d.get_temp(Self::id(field)))
            .unwrap_or_default()
    }

    fn store(self, ctx: &egui::Context, field: egui::Id) {
        ctx.data_mut(|d| d.insert_temp(Self::id(field), self));
    }
}

/// The cells a message field at `at` lays its text in a row: a cell fewer than it has, so the
/// caret after a full row is still on it.
fn room_of(at: Cells) -> usize {
    usize::from(at.width).saturating_sub(1).max(1)
}

/// A message field's engine: egui's multi-line `TextEdit` for `text` at cells `at` of `grid`, as
/// [`field`] is a one-line field's — painting nothing while it edits, selects, takes the
/// clipboard and IME; Shift+Enter its new line, a plain Enter never typed, Tab moving on. Its
/// galley is laid on the cells ([`message_galley`]): each row of the text at a row of cells,
/// every character at its cell. It is laid as many rows higher as the field has scrolled, under
/// a clip of the field's cells, so a click on a row the field shows lands on that row and one
/// outside the field never reaches it. When its caret moves or its text changes, the rows it
/// shows follow the caret. A field not laid in the pass before — a dialog opened again under
/// the same id too — starts afresh: at its top, its caret at its start (egui's would be at its
/// end), nothing to undo from before, as an editor opens a file; a caller that wants another
/// caret sets it once the field has been laid.
pub fn message(ui: &mut egui::Ui, grid: &Grid, at: Cells, id: egui::Id, text: &mut String) {
    let ctx = ui.ctx().clone();
    let room = room_of(at);
    let shown = usize::from(at.height).max(1);
    let mut view = MessageView::load(&ctx, id);
    let now = ctx.cumulative_pass_nr();
    if view.laid.is_none_or(|pass| pass + 1 < now) {
        view = MessageView::default();
        egui::text_edit::TextEditState::default().store(&ctx, id);
    }
    view.laid = Some(now);
    let field = grid.rect(at);
    let above = view.top as f32 * CELL.y;
    let tall = (view.rows.max(shown) as f32 * CELL.y).max(field.height() + above);
    let rect = egui::Rect::from_min_size(
        field.min - egui::vec2(0.0, above),
        egui::vec2(field.width(), tall),
    );
    let mut engine = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    engine.shrink_clip_rect(field);
    engine.set_opacity(0.0);
    let inside = egui::Frame::NONE.inner_margin(egui::Margin {
        right: CELL.x as i8,
        ..egui::Margin::ZERO
    });
    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
        message_galley(ui, id, buf.as_str(), room)
    };
    let shift_enter = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::Enter);
    let out = egui::TextEdit::multiline(text)
        .id(id)
        .frame(inside)
        .desired_width(rect.width())
        .desired_rows(shown)
        .cursor_at_end(false)
        .return_key(shift_enter)
        .layouter(&mut layouter)
        .show(&mut engine);
    view.rows = out.galley.rows.len();
    view.caret = out.cursor_range.map(|r| {
        let p = out.galley.pos_from_cursor(r.primary);
        let cell = |v: f32, size: f32| (v / size).round().max(0.0) as usize;
        (cell(p.min.y, CELL.y), cell(p.min.x, CELL.x))
    });
    // The rows as the engine last laid them, this pass (no second look at the text).
    let rev = ctx
        .data(|d| d.get_temp::<Laid>(laid_id(id)))
        .map_or(0, |l| l.rev);
    let seen = (out.cursor_range).map(|r| (r.primary.index.0, rev));
    if let (Some((row, _)), true) = (view.caret, seen != view.seen) {
        if row < view.top {
            view.top = row;
        } else if row >= view.top + shown {
            view.top = row + 1 - shown;
        }
    }
    view.seen = seen;
    view.top = view.top.min(view.rows.saturating_sub(shown));
    view.store(&ctx, id);
}

/// The message field `id` opened afresh before its first lay, its caret before character `caret`
/// of its text: what [`message`] does for a field it did not lay in the pass before — nothing to
/// undo or selected, its rows following the caret — with the caret where the caller puts it, so
/// what is typed in that very pass lands there (the planner's message opens at its end, X4-planner2).
pub fn open_message(ctx: &egui::Context, id: egui::Id, caret: usize) {
    let mut state = egui::text_edit::TextEditState::default();
    let at = egui::text::CCursorRange::one(egui::text::CCursor::new(caret));
    state.cursor.set_char_range(Some(at));
    state.store(ctx, id);
    let laid = Some(ctx.cumulative_pass_nr().saturating_sub(1));
    MessageView {
        laid,
        ..MessageView::default()
    }
    .store(ctx, id);
}

/// A row of a message field's text: its bytes in the text, the characters before it, and whether
/// a `\n` ends it. Its glyphs are not kept: its bytes are cut again where they are wanted.
#[derive(Debug, Clone)]
struct TextRow {
    bytes: std::ops::Range<usize>,
    /// Where the glyphs that stand on the field's cells end: the blanks hung past them are
    /// never drawn, so a row's cells are drawn from its first bytes alone.
    ink: usize,
    first: usize,
    newline: bool,
}

/// The rows a message field lays `text` in, `room` cells wide: each of its lines broken by cells
/// as [`wrap`] breaks a text — after its last blank that fits, else after its last whole glyph —
/// with nothing dropped: the blanks at a break end the row above, past `room` if they must (no
/// cell shows them there), so every character is on a row; each row says where the glyphs on
/// the field's `room + 1` cells end. One pass over the text, each line's glyphs held only while
/// it is cut. Each glyph's cells are those a field lays it in on its screen (`wide`, an
/// ambiguous-wide terminal: [`field_glyph`], F-wide-rest).
fn cut_rows(text: &str, room: usize, wide: bool) -> Vec<TextRow> {
    let room = room.max(1);
    let mut out = vec![];
    let (mut at, mut before) = (0, 0);
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        // Each glyph: its byte in the line, the characters before it there, its cells, a blank.
        let mut all = vec![];
        let mut chars = 0;
        for (i, g) in line.grapheme_indices(true) {
            all.push((i, chars, field_glyph(g, wide).1, g == " "));
            chars += g.chars().count();
        }
        count(Work::Cut, all.len());
        let mut start = 0;
        loop {
            let (mut end, mut after_blank, mut used, mut ink) = (start, None, 0, None);
            while let Some(&(_, _, w, blank)) = all.get(end) {
                if ink.is_none() && used + w > room + 1 {
                    ink = Some(end);
                }
                if blank {
                    (end, used) = (end + 1, used + w);
                    after_blank = Some(end);
                    continue;
                }
                if used + w > room {
                    break;
                }
                (end, used) = (end + 1, used + w);
            }
            if end < all.len() {
                end = match after_blank {
                    Some(b) => b,
                    // A glyph wider than the row: on a row of its own.
                    None if end == start => start + 1,
                    None => end,
                };
            }
            let byte_at = |i: usize| all.get(i).map_or(line.len(), |g| g.0);
            let char_at = |i: usize| all.get(i).map_or(chars, |g| g.1);
            let last = end >= all.len();
            let ink = ink.map_or(end, |i| i.min(end));
            out.push(TextRow {
                bytes: at + byte_at(start)..at + byte_at(end),
                ink: at + byte_at(ink),
                first: before + char_at(start),
                newline: last && lines.peek().is_some(),
            });
            if last {
                break;
            }
            start = end;
        }
        (at, before) = (at + line.len() + 1, before + chars + 1);
    }
    out
}

/// The glyphs of `row` of `text` — all of them, or (`drawn`) those on the field's cells: each
/// grapheme as the field's screen shows it (`wide`, [`field_glyph`]), the characters before it in
/// the text, its cell in the row and its cells.
fn row_glyphs<'a>(
    text: &'a str,
    row: &TextRow,
    (drawn, wide): (bool, bool),
) -> impl Iterator<Item = (&'a str, usize, usize, usize)> + 'a {
    let (mut chars, mut x) = (row.first, 0);
    let end = if drawn { row.ink } else { row.bytes.end };
    text[row.bytes.start..end].graphemes(true).map(move |g| {
        count(Work::Cut, 1);
        let (shown, w) = field_glyph(g, wide);
        let glyph = (shown, chars, x, w);
        (chars, x) = (chars + g.chars().count(), x + w);
        glyph
    })
}

/// One glyph `g` as a field lays it on its screen ([`field_glyphs`]): itself and its cells, or —
/// `wide`, an ambiguous-wide terminal — a box line or block as its stand-in, a letter of
/// ambiguous width in two cells.
fn field_glyph(g: &str, wide: bool) -> (&str, usize) {
    if !wide {
        return (g, cells::width(g));
    }
    let shown = match term::stand_in(g) {
        Some(stand_in) => stand_in,
        None => g,
    };
    (shown, term::laid_cells(shown, cells::width(shown)))
}

/// A message field's text as last laid on cells, kept by its field while its text and room stay:
/// the text itself (its identity, compared byte for byte), the room, a revision counted up each
/// time it is laid again, its rows, and the galley egui's engine reads (laid the first time it
/// is wanted).
#[derive(Clone)]
struct Laid {
    text: Arc<str>,
    room: usize,
    /// Laid for an ambiguous-wide terminal ([`field_glyph`], F-wide-rest).
    wide: bool,
    rev: u64,
    rows: Arc<Vec<TextRow>>,
    galley: Option<Arc<egui::Galley>>,
}

fn laid_id(field: egui::Id) -> egui::Id {
    field.with("sopen-message-laid")
}

/// The rows of `text` for the message field `id`, `room` cells wide: the ones it keeps while
/// they are this very text's at this room and for this terminal (ambiguous-wide or not) — the
/// kept text compared with it byte for byte, never by a hash two texts can share — else cut
/// again ([`cut_rows`]) and kept.
fn laid(ctx: &egui::Context, id: egui::Id, text: &str, room: usize) -> Laid {
    let wide = cells::ambiguous_wide(ctx);
    let kept: Option<Laid> = ctx.data(|d| d.get_temp(laid_id(id)));
    let rev = kept.as_ref().map_or(0, |k| k.rev + 1);
    let same = |k: &Laid| k.room == room && k.wide == wide && k.text.len() == text.len();
    if let Some(kept) = kept.filter(same) {
        count(Work::Checked, text.len());
        if *kept.text == *text {
            return kept;
        }
    }
    let fresh = Laid {
        text: Arc::from(text),
        room,
        wide,
        rev,
        rows: Arc::new(cut_rows(text, room, wide)),
        galley: None,
    };
    ctx.data_mut(|d| d.insert_temp(laid_id(id), fresh.clone()));
    fresh
}

/// `text` laid for the message field `id`, `room` cells wide: a galley of its rows
/// ([`cut_rows`]), each a row of cells, every character a glyph at its cell as [`on_cells`]
/// places a field's — made from egui's galley of one blank, its glyphs with no vertices (the
/// engine paints nothing; a selection only adds its rectangle) — and kept with the rows, so a
/// pass that changes nothing lays nothing. Only egui's interaction reads it.
fn message_galley(ui: &egui::Ui, id: egui::Id, text: &str, room: usize) -> Arc<egui::Galley> {
    let ctx = ui.ctx().clone();
    let mut kept = laid(&ctx, id, text, room);
    if let Some(galley) = &kept.galley {
        return galley.clone();
    }
    let font = egui::FontSelection::Default.resolve(ui.style());
    let simple = |t: &str| {
        let mut job =
            egui::text::LayoutJob::simple(t.to_string(), font.clone(), cga::WHITE, f32::INFINITY);
        job.keep_trailing_whitespace = true;
        job
    };
    let blank = ui.fonts_mut(|f| f.layout_job(simple(" ")));
    let Some((row0, glyph0)) = (blank.rows.first()).and_then(|r| Some((r, *r.row.glyphs.first()?)))
    else {
        return blank;
    };
    let mut template = (*row0.row).clone();
    template.glyphs = vec![];
    template.visuals = Default::default();
    let mut placed = Vec::with_capacity(kept.rows.len());
    let mut right = 0.0f32;
    for (k, r) in kept.rows.iter().enumerate() {
        let mut row = template.clone();
        for (g, _, x, w) in row_glyphs(text, r, (false, kept.wide)) {
            for (c, chr) in g.chars().enumerate() {
                let mut glyph = glyph0;
                (glyph.chr, glyph.first_vertex) = (chr, 0);
                (glyph.pos.x, glyph.advance_width) = match c {
                    0 => (x as f32 * CELL.x, w as f32 * CELL.x),
                    _ => ((x + w) as f32 * CELL.x, 0.0),
                };
                row.glyphs.push(glyph);
            }
        }
        count(Work::Glyphs, row.glyphs.len());
        row.size = egui::vec2(row.glyphs.last().map_or(0.0, |g| g.max_x()), CELL.y);
        right = right.max(row.size.x);
        placed.push(egui::epaint::text::PlacedRow {
            pos: egui::pos2(0.0, k as f32 * CELL.y),
            row: Arc::new(row),
            ends_with_newline: r.newline,
        });
    }
    let mut laid_out = (*blank).clone();
    laid_out.job = Arc::new(simple(text));
    laid_out.rect = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(right, placed.len() as f32 * CELL.y),
    );
    laid_out.mesh_bounds = laid_out.rect;
    (laid_out.num_vertices, laid_out.num_indices) = (0, 0);
    laid_out.elided = false;
    laid_out.rows = placed;
    let galley = Arc::new(laid_out);
    kept.galley = Some(galley.clone());
    ctx.data_mut(|d| d.insert_temp(laid_id(id), kept));
    galley
}

/// The message field at cells `at` of `buf`, as its engine `id` holds `text`: black cells, the
/// rows it shows of the text in white (its kept rows, [`laid`], from the first it shows; only
/// those cut again into glyphs; in an ambiguous-wide terminal laid at that terminal's cells, a
/// letter in two, [`field_glyph`]), the selection
/// in the bar's colours while `focused`; while `focused`, the caret's cell when its row shows.
pub fn message_cells(
    ctx: &egui::Context,
    buf: &mut Buffer,
    at: Cells,
    id: egui::Id,
    text: &str,
    focused: bool,
) -> Option<Position> {
    let p = chrome::PALETTE;
    let plain = Pen::new(p.field_text, cga::BLACK);
    let marked = Pen::new(p.bar_text, p.bar);
    cells::fill(buf, at, plain);
    let view = MessageView::load(ctx, id);
    let range = (egui::text_edit::TextEditState::load(ctx, id))
        .and_then(|s| s.cursor.char_range())
        .map(|r| (r.primary.index.0, r.secondary.index.0));
    let (lo, hi) = match range {
        Some((a, b)) if focused => (a.min(b), a.max(b)),
        _ => (0, 0),
    };
    let (width, shown) = (usize::from(at.width), usize::from(at.height));
    let kept = laid(ctx, id, text, room_of(at));
    for (k, row) in kept.rows.iter().enumerate().skip(view.top).take(shown) {
        let y = at.y + (k - view.top) as u16;
        for (g, first, x, w) in row_glyphs(text, row, (true, kept.wide)) {
            if w == 0 || x + w > width {
                continue;
            }
            let pen = if first >= lo && first < hi {
                marked
            } else {
                plain
            };
            cells::put_laid(buf, at.x + x as u16, y, g, w, pen);
        }
    }
    let (row, col) = view.caret.filter(|_| focused)?;
    let on = row >= view.top && row < view.top + shown;
    on.then(|| {
        let col = col.min(width.saturating_sub(1));
        Position::new(at.x + col as u16, at.y + (row - view.top) as u16)
    })
}

/// The field's engine: egui's `TextEdit` for `text`, `tweak`ed, at cells `at` of `grid`, in a ui
/// that paints nothing — each of its shapes a `Noop` — while it edits, selects, takes the
/// clipboard and IME. Its galley is laid on the cells ([`on_cells`]): every character at the x
/// of its cell, a glyph as wide as its cells, so egui's click, drag, scroll and IME rectangle
/// agree with what the cells show; its text area is a cell narrower than the field, so the caret
/// after the last character it shows is on the field's last cell. How far egui scrolled its
/// galley is what the cells then show ([`field_cells`]): the two views are one. In an
/// ambiguous-wide terminal its cells are that terminal's ([`field_glyphs`]), so egui scrolls by
/// the cells the text takes there (F-wide-rest).
pub fn field(
    ui: &mut egui::Ui,
    grid: &Grid,
    at: Cells,
    id: egui::Id,
    text: &mut String,
    tweak: impl FnOnce(egui::TextEdit) -> egui::TextEdit,
) {
    let wide = cells::ambiguous_wide(ui.ctx());
    let rect = grid.rect(at);
    let mut engine = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    engine.set_opacity(0.0);
    let inside = egui::Frame::NONE.inner_margin(egui::Margin {
        right: CELL.x as i8,
        ..egui::Margin::ZERO
    });
    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
        let font = egui::FontSelection::Default.resolve(ui.style());
        let mut job =
            egui::text::LayoutJob::simple_singleline(buf.as_str().to_string(), font, cga::WHITE);
        job.keep_trailing_whitespace = true;
        on_cells(ui.fonts_mut(|f| f.layout_job(job)), wide)
    };
    let edit = egui::TextEdit::singleline(text)
        .id(id)
        .frame(inside)
        .desired_width(rect.width())
        .layouter(&mut layouter);
    let out = tweak(edit).show(&mut engine);
    let scrolled = (out.text_clip_rect.left() - out.galley_pos.x) / CELL.x;
    let first = scrolled.round().max(0.0) as usize;
    ui.ctx()
        .data_mut(|d| d.insert_temp(first_shown_id(id), first));
}

/// `galley` (one row) with each character at its cell: a glyph at the x of the cells before it,
/// as wide as its cells, on the screen it is laid out for (`wide`, [`field_glyphs`]); a character
/// after the first of a glyph (a combining mark) at the glyph's end and of no width. Only egui's
/// interaction reads it — the field's engine paints nothing.
fn on_cells(galley: std::sync::Arc<egui::Galley>, wide: bool) -> std::sync::Arc<egui::Galley> {
    let mut laid = (*galley).clone();
    let text = laid.job.text.clone();
    let places = field_glyphs(&text, wide);
    let mut places = places.into_iter().flat_map(|(g, _, x, w)| {
        (g.chars().enumerate()).map(move |(k, _)| if k == 0 { (x, w) } else { (x + w, 0) })
    });
    let mut right = 0.0f32;
    for placed in &mut laid.rows {
        let row = std::sync::Arc::make_mut(&mut placed.row);
        for glyph in &mut row.glyphs {
            if let Some((x, w)) = places.next() {
                glyph.pos.x = x as f32 * CELL.x;
                glyph.advance_width = w as f32 * CELL.x;
            }
        }
        row.size.x = row.glyphs.last().map_or(0.0, |g| g.max_x());
        right = right.max(placed.pos.x + row.size.x);
    }
    laid.rect.max.x = laid.rect.min.x + right;
    std::sync::Arc::new(laid)
}

/// Each glyph of `text`: itself, the characters before it, the cells before it, its cells.
fn glyphs(text: &str) -> Vec<(&str, usize, usize, usize)> {
    let (mut chars, mut x) = (0, 0);
    let mut out = vec![];
    for g in text.graphemes(true) {
        let w = cells::width(g);
        out.push((g, chars, x, w));
        chars += g.chars().count();
        x += w;
    }
    out
}

/// Each glyph of `text` as a field lays it — itself as drawn, the characters before it, the cells
/// before it, its cells: the grid's ([`glyphs`]); or — `wide`, an ambiguous-wide terminal — that
/// terminal's: a box line or block as its stand-in (`term::stand_in`: a typed text has no frame
/// around it, so each is its own), a letter of ambiguous width two cells, its second marked
/// ([`cells::put_laid`]). Laid so, its printer moves nothing in a field, and the field's engine
/// has each glyph where that terminal shows it: a click, the caret, the selection and how far it
/// scrolls are that terminal's cells (F-wide-rest).
fn field_glyphs(text: &str, wide: bool) -> Vec<(&str, usize, usize, usize)> {
    if !wide {
        return glyphs(text);
    }
    let (mut chars, mut x) = (0, 0);
    let mut out = vec![];
    for g in text.graphemes(true) {
        let (shown, w) = field_glyph(g, true);
        out.push((shown, chars, x, w));
        chars += g.chars().count();
        x += w;
    }
    out
}

/// The cells of `text` before character `at` (a glyph that starts before it counts whole), as a
/// field lays it (`wide`, [`field_glyphs`]).
fn cells_before(text: &str, at: usize, wide: bool) -> usize {
    (field_glyphs(text, wide).into_iter())
        .filter(|&(_, first, _, _)| first < at)
        .map(|(_, _, x, w)| x + w)
        .next_back()
        .unwrap_or(0)
}

/// Where the field `id` keeps the first cell of its text it shows: how far its engine scrolled.
fn first_shown_id(id: egui::Id) -> egui::Id {
    id.with("sopen-field-first-shown")
}

/// The field at cells `at` of `buf`, as its engine `id` holds `text`: black cells, the text in
/// white from the first cell its engine shows ([`field`]), the selection in the bar's
/// colours, a wide glyph never cut in half; while `focused`, the selection shows and the caret's
/// cell is returned. In an ambiguous-wide terminal each glyph at that terminal's cells, a letter
/// laid in two ([`field_glyphs`], F-wide-rest).
pub fn field_cells(
    ctx: &egui::Context,
    buf: &mut Buffer,
    at: Cells,
    id: egui::Id,
    text: &str,
    focused: bool,
) -> Option<Position> {
    let p = chrome::PALETTE;
    let plain = Pen::new(p.field_text, cga::BLACK);
    let marked = Pen::new(p.bar_text, p.bar);
    let wide = cells::ambiguous_wide(ctx);
    cells::fill(buf, at, plain);
    let range = (egui::text_edit::TextEditState::load(ctx, id))
        .and_then(|s| s.cursor.char_range())
        .map(|r| (r.primary.index.0, r.secondary.index.0));
    let (lo, hi) = match range {
        Some((a, b)) if focused => (a.min(b), a.max(b)),
        _ => (0, 0),
    };
    let room = usize::from(at.width);
    let start = ctx
        .data(|d| d.get_temp::<usize>(first_shown_id(id)))
        .unwrap_or(0);
    for (g, first, x, w) in field_glyphs(text, wide) {
        if w == 0 || x < start || x + w - start > room {
            continue;
        }
        let pen = if first >= lo && first < hi {
            marked
        } else {
            plain
        };
        let cx = at.x + (x - start) as u16;
        cells::put_laid(buf, cx, at.y, g, w, pen);
    }
    let caret = range.map_or(0, |(primary, _)| cells_before(text, primary, wide));
    let caret = caret.saturating_sub(start).min(room.saturating_sub(1));
    focused.then(|| Position::new(at.x + caret as u16, at.y))
}
