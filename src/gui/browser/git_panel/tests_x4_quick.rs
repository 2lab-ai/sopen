//! X4-quick's tests (10 §17): the quick edits' dialogs in cells through the kit (03 §7.8.1) —
//! reword, squash, author and dates — and their plan's confirmation.
//!
//! Each dialog stands in a host that lays a screen of cells under it and blanks what the dialog
//! says it covers first ([`QuickDialog::covers`]), so a terminal (`term::compose` of the pass's
//! layers) shows the window's cells exactly. No git runs: every dialog is given a planner of the
//! test's own, whose plan names the edit it was asked for. Keys and clicks go through the test
//! kit, several in one pass where it matters.

use super::planner::{self, EditPlanner, QuickDialog, QuickEnd, QuickOpened};
use super::tests_s4::repo;
use super::tests_x4_dialogs::{printed_inside, printed_wide};
use crate::git::actions::{Confirmation, Need, Plan, Refused, Repo};
use crate::git::model::{CommitRow, Oid};
use crate::git::rebase::{Author, Commit, CommitterDate, Date, Edit, EditId, Quick, Split};
use crate::gui::browser::ops::dialog::choice_id;
use crate::gui::cells::{self, Buffer, Cells, Grid, Layer, Pen, Position};
use crate::gui::chrome::{self, PALETTE};
use crate::gui::term;
use crate::gui::testkit::{self, Driver};
use crate::gui::Window;
use eframe::egui::{self, Color32, Event, Key, Modifiers, Pos2};
use std::cell::RefCell;
use std::sync::Arc;

const CELL: egui::Vec2 = chrome::CELL;

// ---------------------------------------------------------------------------------------------
// Fixtures.

fn oid(c: char) -> Oid {
    Oid::parse(&c.to_string().repeat(40)).expect("a hex digit")
}

/// 2026-11-11 18:24:00 +0900.
const WHEN: Date = Date {
    seconds: 1_794_389_040,
    offset_minutes: 540,
};

fn ada(name: &str) -> Author {
    Author {
        name: name.into(),
        email: "ada@example.com".into(),
        date: WHEN,
        committer: CommitterDate::Keep,
    }
}

/// Commit `c` on `parent` (none: a root), by `name`: its message `<subject>`, a blank line and a
/// body.
fn commit_by(c: char, parent: Option<char>, subject: &str, name: &str) -> Commit {
    Commit {
        row: CommitRow {
            oid: oid(c),
            parents: parent.into_iter().map(oid).collect(),
            author_name: name.into(),
            author_email: "ada@example.com".into(),
            author_time: WHEN.seconds,
            commit_time: WHEN.seconds,
            subject: subject.into(),
        },
        message: format!("{subject}\n\nbody of {subject}\n"),
        message_lossy: false,
        author: ada(name),
        committed: WHEN,
    }
}

fn commit(c: char, parent: Option<char>, subject: &str) -> Commit {
    commit_by(c, parent, subject, "Ada")
}

/// `third` (c) on `second` (b) on `first` (a, the root).
fn third() -> Commit {
    commit('c', Some('b'), "third")
}

fn second() -> Commit {
    commit('b', Some('a'), "second")
}

thread_local! {
    /// Every edit a test's planner was asked for, in order (each test runs on its own thread).
    static EDITS: RefCell<Vec<Edit>> = const { RefCell::new(Vec::new()) };
}

fn edits() -> Vec<Edit> {
    EDITS.with(|e| e.borrow().clone())
}

/// What the fake planner calls an edit.
fn what(edit: &Edit) -> &'static str {
    match edit {
        Edit::Quick(q) => q.id().as_str(),
        Edit::Plan(_) => "plan",
        Edit::SplitStop { .. } => "split-stop",
        Edit::ContinueSplit(_) => "continue-split",
    }
}

/// The command line the fake planner shows for `edit`: every part of it, so what a dialog shows
/// can be held to what it returns.
fn describe(edit: &Edit) -> String {
    match edit {
        Edit::Quick(Quick::Reword { commit, message }) => {
            format!("reword {} {message:?}", commit.short())
        }
        Edit::Quick(Quick::Squash { commit, message }) => {
            format!("squash {} {message:?}", commit.short())
        }
        Edit::Quick(Quick::Author { commit, author }) => format!(
            "author {} {} <{}> {}{:+} {:?}",
            commit.short(),
            author.name,
            author.email,
            author.date.seconds,
            author.date.offset_minutes,
            author.committer
        ),
        other => format!("git {}", what(other)),
    }
}

fn plan(confirm: Confirmation) -> Plan {
    Plan {
        confirm: Some(confirm),
        backups: Vec::new(),
        message: String::new(),
        steps: Vec::new(),
        changes_files: false,
    }
}

/// A planner whose every plan has a confirmation naming the edit in each part.
fn fake(edit: &Edit, _: &Repo) -> Result<Plan, Refused> {
    EDITS.with(|e| e.borrow_mut().push(edit.clone()));
    let name = what(edit);
    Ok(plan(Confirmation {
        title: format!("Fake {name}"),
        loses: Some(format!("{name} loses this")),
        changes: vec![format!("{name}: 11111111 → 22222222")],
        backups: vec!["heads/main".into()],
        commands: vec![describe(edit)],
        notes: vec![format!("{name} note")],
    }))
}

/// [`fake`]'s plan, which also says the git it was planned on: a refresh with another one is
/// another plan.
fn versioned(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(edit, repo)?;
    if let Some(c) = &mut p.confirm {
        c.notes = vec![format!("planned on git {}", repo.version.text)];
    }
    Ok(p)
}

/// [`fake`]'s plan whose title says the git it was planned on, and nothing else does.
fn titled(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(edit, repo)?;
    if let Some(c) = &mut p.confirm {
        c.title = format!("Fake {} on git {}", what(edit), repo.version.text);
    }
    Ok(p)
}

/// [`fake`]'s plan whose line of what is lost says the git it was planned on, and nothing else
/// does.
fn lost_on(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(edit, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some(format!(
            "{} loses this on git {}",
            what(edit),
            repo.version.text
        ));
    }
    Ok(p)
}

/// A plan that holds no message, as the real one's command lines do not (it goes on stdin).
fn plain(edit: &Edit, _: &Repo) -> Result<Plan, Refused> {
    Ok(plan(Confirmation {
        title: format!("Plain {}", what(edit)),
        loses: None,
        changes: Vec::new(),
        backups: vec!["heads/main".into()],
        commands: vec![format!("git {}", what(edit))],
        notes: Vec::new(),
    }))
}

/// A planner that refuses everything (03 §8.6).
fn refuse(edit: &Edit, _: &Repo) -> Result<Plan, Refused> {
    EDITS.with(|e| e.borrow_mut().push(edit.clone()));
    Err(Refused("an ignored file is in the way: build/out.o".into()))
}

/// The same repository, read by another git (a refresh's snapshot).
fn refreshed() -> Repo {
    let mut r = repo();
    r.version.text = "2.46.0".into();
    r
}

fn dialog(opened: QuickOpened) -> QuickDialog {
    match opened {
        QuickOpened::Dialog(d) => *d,
        other => panic!("not a dialog: {other:?}"),
    }
}

/// Quick edit `id` on [`third`], [`second`] below it.
fn open(id: EditId, planner: EditPlanner) -> QuickDialog {
    dialog(QuickDialog::open(
        id,
        &third(),
        Some(&second()),
        &repo(),
        planner,
    ))
}

fn reword(message: &str) -> QuickEnd {
    QuickEnd::Run(Edit::Quick(Quick::Reword {
        commit: oid('c'),
        message: message.into(),
    }))
}

// ---------------------------------------------------------------------------------------------
// The host: a screen of cells, the dialog over it.

struct Host {
    dialog: Option<QuickDialog>,
    planner: EditPlanner,
    ends: Vec<QuickEnd>,
    /// What the dialog said it covers, last pass.
    covers: Vec<Cells>,
    /// Passes left in which the dialog is not drawn (a viewer over it, `browser.rs`' Enter
    /// viewer): the screen shows something else.
    skip: usize,
    /// Each frame's first pass asks egui to discard it (a second pass runs, its output shown).
    discard: bool,
    /// The passes run.
    passes: usize,
}

impl Window for Host {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.passes += 1;
        if self.discard && ctx.current_pass_index() == 0 {
            ctx.request_discard("a test's discarded pass");
        }
        let grid = Grid::over(ctx.content_rect());
        // The screen under it, the cells it covers blanked first (cells.rs's rule).
        let body = Pen::new(PALETTE.text, PALETTE.back);
        let mut under = Buffer::empty(grid.all());
        cells::fill(&mut under, grid.all(), body);
        // No blank cell anywhere: a cell left as it was under a dialog shows.
        let words = "한글under".repeat(30);
        for y in 0..grid.rows {
            cells::put(&mut under, 0, y, &words, usize::from(grid.cols), body);
        }
        let hidden = self.skip > 0;
        self.skip = self.skip.saturating_sub(1);
        self.covers = match (&self.dialog, hidden) {
            (Some(d), false) => d.covers(&grid, cells::ambiguous_wide(&ctx)),
            _ => Vec::new(),
        };
        for c in &self.covers {
            cells::fill(&mut under, *c, body);
        }
        cells::paint(ui.painter(), grid.origin, &under, None);
        if hidden {
            return;
        }
        if let Some(d) = &mut self.dialog {
            if let Some(end) = d.ui(&ctx, grid, self.planner) {
                self.dialog = None;
                self.ends.push(end);
            }
        }
    }

    fn ready(&self) -> bool {
        true
    }
}

struct Fx {
    drv: Driver,
    host: Host,
}

impl Fx {
    /// `d` on a `cols`×`rows` grid, laid out twice (a new modal is laid out unseen first).
    fn new(d: QuickDialog, planner: EditPlanner, cols: u16, rows: u16) -> Fx {
        let mut fx = Fx::unseen(d, planner, cols, rows);
        fx.idle(2);
        fx
    }

    /// `d` on a `cols`×`rows` grid, no pass run yet.
    fn unseen(d: QuickDialog, planner: EditPlanner, cols: u16, rows: u16) -> Fx {
        Fx {
            drv: Driver::new(f32::from(cols) * CELL.x, f32::from(rows) * CELL.y),
            host: Host {
                dialog: Some(d),
                planner,
                ends: Vec::new(),
                covers: Vec::new(),
                skip: 0,
                discard: false,
                passes: 0,
            },
        }
    }

    /// Another dialog in the same window (its egui memory kept), laid out twice.
    fn reopen(&mut self, d: QuickDialog) {
        self.host.dialog = Some(d);
        self.idle(2);
    }

    fn idle(&mut self, n: usize) {
        self.drv.idle(&mut self.host, n);
    }

    /// One pass with `events`, then one without.
    fn frame(&mut self, events: Vec<Event>) {
        self.drv.frame(&mut self.host, events, Modifiers::NONE);
        self.idle(1);
    }

    /// One pass with `events` and no other: what the owner saw is the pass before.
    fn raw(&mut self, events: Vec<Event>) {
        self.drv.frame(&mut self.host, events, Modifiers::NONE);
    }

    fn dialog_mut(&mut self) -> &mut QuickDialog {
        self.host.dialog.as_mut().expect("still open")
    }

    fn press(&mut self, key: Key) {
        self.drv.key(&mut self.host, key, Modifiers::NONE);
    }

    fn focus(&mut self, on: egui::Id) {
        self.drv.ctx.memory_mut(|m| m.request_focus(on));
        self.idle(2);
    }

    fn focused(&self) -> Option<egui::Id> {
        self.drv.ctx.memory(|m| m.focused())
    }

    fn click(&mut self, text: &str) {
        self.drv.click_text_on_top(&mut self.host, text);
        self.idle(1);
    }

    /// Cmd/Ctrl+A in the field `n`, then `text` typed over all of it.
    fn retype(&mut self, n: usize, text: &str) {
        self.focus(planner::quick_field(n));
        self.drv
            .key(&mut self.host, Key::A, testkit::command(false));
        self.frame(vec![Event::Text(text.into())]);
    }

    fn draft(&self) -> Edit {
        (self.host.dialog.as_ref())
            .expect("still open")
            .draft()
            .clone()
    }

    /// The dialog's layer: the one whose rows hold `title`.
    fn boxed(&self, title: &str) -> Arc<Layer> {
        boxed(&self.drv, title).unwrap_or_else(|| panic!("no layer titled {title:?}"))
    }

    /// The dialog's rows, one string.
    fn shown(&self, title: &str) -> String {
        rows(&self.boxed(title)).join("\n")
    }
}

fn boxed(drv: &Driver, title: &str) -> Option<Arc<Layer>> {
    cells::layers(&drv.ctx).into_iter().find(|l| {
        let a = l.buf.area;
        (a.top()..a.bottom()).any(|y| cells::row_text(&l.buf, y).0.contains(title))
    })
}

fn rows(l: &Layer) -> Vec<String> {
    let a = l.buf.area;
    (a.top()..a.bottom())
        .map(|y| cells::row_text(&l.buf, y).0)
        .collect()
}

/// Where `text` first stands in the layer.
fn place(l: &Arc<Layer>, text: &str) -> Cells {
    let hits = cells::find(std::slice::from_ref(l), text);
    hits.first()
        .unwrap_or_else(|| panic!("{text:?} not in {:#?}", rows(l)))
        .cells
}

fn pen_at(l: &Layer, x: u16, y: u16) -> (Option<Color32>, Option<Color32>) {
    let a = l.buf.area;
    let seen = &l.seen()[usize::from(y - a.y)][usize::from(x - a.x)];
    (seen.fg, seen.bg)
}

fn pen_of(l: &Arc<Layer>, text: &str) -> (Option<Color32>, Option<Color32>) {
    let at = place(l, text);
    pen_at(l, at.x, at.y)
}

fn text_pen() -> (Option<Color32>, Option<Color32>) {
    (Some(PALETTE.dialog_text), Some(PALETTE.dialog_back))
}

fn weak_pen() -> (Option<Color32>, Option<Color32>) {
    (Some(PALETTE.dialog_weak), Some(PALETTE.dialog_back))
}

fn error_pen() -> (Option<Color32>, Option<Color32>) {
    (Some(PALETTE.dialog_error), Some(PALETTE.dialog_back))
}

fn field_pen() -> (Option<Color32>, Option<Color32>) {
    (Some(PALETTE.field_text), Some(chrome::cga::BLACK))
}

/// The middle of cell (`x`, `y`) in points.
fn at_cell(x: u16, y: u16) -> Pos2 {
    Pos2::new((f32::from(x) + 0.5) * CELL.x, (f32::from(y) + 0.5) * CELL.y)
}

/// What a terminal shows of the pass (`term::compose`), every cell the window's: per cell the
/// last layer painted there (one whose cell has no colour of its own lets the one under show),
/// the same character, foreground and background, and the same caret; no hand-off box.
fn same_in_a_terminal(drv: &Driver) -> term::Screen {
    let layers = cells::layers(&drv.ctx);
    let r = drv.ctx.content_rect();
    let (cols, rows) = ((r.width() / CELL.x) as u16, (r.height() / CELL.y) as u16);
    let screen = term::compose(&drv.ctx, &layers, cols, rows);
    assert_eq!(screen.hand_offs, vec![], "every cell is the window's");
    for y in 0..rows {
        for x in 0..cols {
            let at = Position::new(x, y);
            let want = (layers.iter().rev())
                .find(|l| {
                    l.buf.area.contains(at)
                        && !matches!(l.buf[at].bg, ratatui_core::style::Color::Reset)
                })
                .map(|l| &l.buf[at])
                .expect("a layer under every cell");
            let got = &screen.buf[at];
            assert_eq!(
                (want.symbol(), want.fg, want.bg),
                (got.symbol(), got.fg, got.bg),
                "cell {x},{y}"
            );
        }
    }
    let caret = layers.iter().rev().find_map(|l| l.caret);
    assert_eq!(screen.caret, caret, "the caret's cell");
    screen
}

fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    }
}

fn down(k: Key) -> Event {
    key(k, true, Modifiers::NONE)
}

/// Space as egui-winit sends it: the key and its text in one pass.
fn space() -> Vec<Event> {
    vec![down(Key::Space), Event::Text(" ".into())]
}

// ---------------------------------------------------------------------------------------------
// The dialogs in cells.

/// F2's Reword in cells: its lost line, the message field (typed into in Hangul, at its start, as
/// a message field opens), the plan — what changes, the backups, the command line (a heading's
/// lines two cells in), the note — then `[ Run ]`, `[ Cancel ]` and the hint; the same cells in a
/// terminal, the caret in the message after what was typed.
#[test]
fn x4q_reword_is_cells_in_both_backends() {
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    assert_eq!(fx.focused(), Some(planner::quick_field(0)), "the message");
    fx.frame(vec![Event::Text("한글 ".into())]);
    let message = "한글 third\n\nbody of third\n";
    assert_eq!(
        fx.draft(),
        Edit::Quick(Quick::Reword {
            commit: oid('c'),
            message: message.into()
        })
    );
    let l = fx.boxed("Fake reword");
    let all = rows(&l).join("\n");
    for text in [
        "reword loses this",
        "Message",
        "한글 third",
        "body of third",
        "Changes",
        "  reword: 11111111 → 22222222",
        "Backed up first, under refs/sopen-backup/<stamp>/",
        "  heads/main",
        "Runs",
        &format!("  reword cccccccc {message:?}"),
        "reword note",
        "[ Run ]  [ Cancel ]",
        "Enter runs · Esc cancels",
    ] {
        assert!(all.contains(text), "{text:?} not in the dialog:\n{all}");
    }
    assert_eq!(pen_of(&l, "한글 third"), field_pen(), "the message's cells");
    assert_eq!(pen_of(&l, "Changes"), weak_pen(), "a heading");
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    assert_eq!(pen_of(&l, "Enter runs"), weak_pen(), "the hint");
    let lost = place(&l, "reword loses this").y;
    assert_eq!(place(&l, "Message").y, lost + 2, "a blank row after it");
    let screen = same_in_a_terminal(&fx.drv);
    let caret = screen.caret.expect("the message's caret");
    let typed = place(&l, "한글 ");
    assert_eq!((caret.x, caret.y), (typed.right(), typed.y), "after it");
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [reword(message)]);
}

/// Every quick edit (the history row's and F2's and F8's: Drop's has no options) and a
/// confirmation built elsewhere (an edit stop's Split, a split's Continue) is cells: its box
/// titled with its plan, the plan's command line, the buttons, what it covers, the same cells in a
/// terminal.
#[test]
fn x4q_every_quick_edit_and_confirmation_is_cells() {
    let split = Split {
        commit: oid('c'),
        paths: vec!["문서.txt".into()],
    };
    let mut cases: Vec<QuickDialog> = (EditId::ALL.into_iter())
        .filter(|id| *id != EditId::Plan)
        .map(|id| open(id, fake))
        .collect();
    for edit in [
        Edit::SplitStop { commit: oid('c') },
        Edit::ContinueSplit(split),
    ] {
        cases.push(dialog(QuickDialog::confirm(edit, &repo(), fake)));
    }
    for d in cases {
        let edit = d.draft().clone();
        let name = what(&edit);
        let fx = Fx::new(d, fake, 100, 30);
        let title = format!("Fake {name}");
        let l = boxed(&fx.drv, &title).unwrap_or_else(|| panic!("{name}: not in cells"));
        let all = rows(&l).join("\n");
        let runs = describe(&edit);
        assert!(all.contains(&runs), "{name}: {runs:?} not in\n{all}");
        assert!(all.contains("[ Run ]  [ Cancel ]"), "{name}:\n{all}");
        assert_eq!(fx.host.covers.len(), 3, "{name}: the box and its shadow");
        same_in_a_terminal(&fx.drv);
    }
}

/// Squash's message field holds both messages joined, the older first, a blank line between, a
/// row of the field each of their lines; Enter returns them byte for byte.
#[test]
fn x4q_squash_s_field_holds_both_messages() {
    let mut fx = Fx::new(open(EditId::Squash, fake), fake, 100, 30);
    let l = fx.boxed("Fake squash");
    let first = place(&l, "second");
    assert_eq!(pen_at(&l, first.x, first.y), field_pen());
    let row = |text: &str| place(&l, text).y - first.y;
    assert_eq!(row("body of second"), 2);
    assert_eq!(row("third"), 4);
    fx.press(Key::Enter);
    assert_eq!(
        fx.host.ends,
        [QuickEnd::Run(Edit::Quick(Quick::Squash {
            commit: oid('c'),
            message: "second\n\nbody of second\n\nthird\n\nbody of third\n".into()
        }))]
    );
}

/// Author and date: Name, Email and Author date are fields (Name has the keyboard), the
/// committer date a row of one of several; a click and Space choose it, each plans again; a date
/// that does not read is refused in the error colour, `[ Run ]` off, and Enter runs nothing.
#[test]
fn x4q_author_s_fields_and_its_committer_date() {
    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 30);
    assert_eq!(fx.focused(), Some(planner::quick_field(0)), "Name");
    let l = fx.boxed("Fake author");
    let all = rows(&l).join("\n");
    for text in [
        "Name",
        "Email",
        "Author date",
        "Committer date (•) keep  ( ) now  ( ) same as the author date",
    ] {
        assert!(all.contains(text), "{text:?} not in\n{all}");
    }
    for value in ["Ada", "ada@example.com", "2026-11-11 18:24:00 +0900"] {
        assert_eq!(pen_of(&l, value), field_pen(), "{value}");
    }
    let with = |committer| {
        Edit::Quick(Quick::Author {
            commit: oid('c'),
            author: Author {
                committer,
                ..ada("Ada")
            },
        })
    };
    fx.click("( ) now");
    assert_eq!(fx.draft(), with(CommitterDate::Now));
    assert_eq!(edits().last(), Some(&with(CommitterDate::Now)), "planned");
    assert!(fx
        .shown("Fake author")
        .contains(&describe(&with(CommitterDate::Now))));
    fx.focus(choice_id(planner::committer_id(), 2));
    fx.frame(space());
    assert_eq!(fx.draft(), with(CommitterDate::Author));

    // Refused, the dialog shows no plan: its title is the edit's own name.
    fx.retype(2, "yesterday");
    let l = fx.boxed("Author and date");
    assert_eq!(pen_of(&l, planner::BAD_DATE), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "off");
    let planned = edits().len();
    fx.press(Key::Enter);
    fx.click("[ Run ]");
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    assert_eq!(edits().len(), planned, "not planned while refused");
    fx.press(Key::Escape);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel]);
}

/// `[ Run ]` is off while the plan refuses, the refusal in the error colour; Enter and a click on
/// it run nothing.
#[test]
fn x4q_run_is_off_while_the_plan_refuses() {
    let mut fx = Fx::new(open(EditId::Drop, refuse), refuse, 100, 30);
    let l = fx.boxed("Drop");
    let why = "an ignored file is in the way: build/out.o";
    assert_eq!(pen_of(&l, why), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen());
    fx.press(Key::Enter);
    fx.click("[ Run ]");
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
}

/// What the dialog covers is its box and its shadow, and the screen under it is blank there.
#[test]
fn x4q_the_dialog_covers_its_box_and_shadow() {
    let fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    let l = fx.boxed("Fake reword");
    assert_eq!(fx.host.covers.len(), 3, "{:?}", fx.host.covers);
    let frame = fx.host.covers[0];
    assert_eq!(
        cells::row_text(&l.buf, frame.y).0.chars().next(),
        Some('╔'),
        "the box's corner"
    );
    let last = cells::row_text(&l.buf, frame.bottom() - 1).0;
    assert_eq!(
        last.trim_end().chars().last(),
        Some('╝'),
        "its last corner: {last:?}"
    );
    let [right, under] = crate::gui::browser::ops::dialog::shadow_of(frame);
    assert_eq!(
        fx.host.covers[1..],
        [right, under],
        "the shadow's two strips"
    );
    let stood = frame.union(right).union(under);
    assert_eq!(l.buf.area, stood, "the dialog's layer is what it covers");
}

/// A box the grid holds less of than all (Author's fields never give way) says so first, in the
/// error colour; its Run is off and Enter edits nothing, Esc still cancels.
#[test]
fn x4q_a_box_taller_than_the_grid_never_runs() {
    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 14);
    let l = fx.boxed(super::dialogs::TOO_SHORT);
    assert_eq!(pen_of(&l, super::dialogs::TOO_SHORT), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "off");
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    fx.press(Key::Escape);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel]);
}

/// A line of what is lost longer than a narrow grid's row: three rows at 32 cells inside (a
/// 40-column grid), four at 22 (30).
const LONG_LOST: &str =
    "`feature/long-name` has 12 commits on no other branch; 3 files lose their changes";

/// [`fake`]'s plan, its line of what is lost [`LONG_LOST`].
fn long_lost(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(edit, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some(LONG_LOST.into());
    }
    Ok(p)
}

/// The box's inside, its rows' texts without the frame and the blanks at their ends, one line:
/// a text wrapped over rows reads as it was written.
fn inside(l: &Layer) -> String {
    (rows(l).iter())
        .map(|r| r.trim().trim_matches('║').trim())
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The box shows every word of [`LONG_LOST`], in order and in the text's colour, `[ Run ]` on.
fn shows_it_whole_and_runs(l: &Arc<Layer>) {
    let all = inside(l);
    assert!(all.contains(LONG_LOST), "cut:\n{:#?}", rows(l));
    assert_eq!(pen_of(l, "`feature/long-name`"), text_pen());
    assert_eq!(pen_of(l, "[ Run ]"), text_pen(), "Run is on");
    assert!(!all.contains(super::dialogs::LOST_UNSHOWN), "{all}");
}

/// F-lost-line, a quick edit's: Drop's line of what is lost three rows long on a 40×12 grid wraps
/// whole and Enter runs; on 30×10, too small for it beside the rest, the box says first, whole
/// and in the error colour, that the window is too small to show what is lost, `[ Run ]` is off
/// and Enter runs nothing; grown to 40×12, it runs. The same cells in a terminal each time.
#[test]
fn x4q_a_long_lost_line_shows_whole_or_never_runs() {
    let mut fx = Fx::new(open(EditId::Drop, long_lost), long_lost, 40, 12);
    shows_it_whole_and_runs(&fx.boxed("Fake drop"));
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [QuickEnd::Run(_)]),
        "{:?}",
        fx.host.ends
    );

    let mut fx = Fx::new(open(EditId::Drop, long_lost), long_lost, 30, 10);
    let l = fx.boxed("Fake drop");
    let all = inside(&l);
    assert!(
        all.contains(super::dialogs::LOST_UNSHOWN),
        "{:#?}",
        rows(&l)
    );
    assert_eq!(pen_of(&l, "the window is too"), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "Run is off");
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    fx.drv.resize(40.0 * CELL.x, 12.0 * CELL.y);
    fx.idle(2);
    shows_it_whole_and_runs(&fx.boxed("Fake drop"));
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [QuickEnd::Run(_)]),
        "{:?}",
        fx.host.ends
    );
}

/// F-lost-line: Author and date (its fields never give way, its committer date a row of choices
/// that does) with a line of what is lost three rows long, on a 40×14 grid too short for the box
/// even with that line cut: it says first, whole and in the error colour, that the window is too
/// small to show what is lost; Run is off and Enter edits nothing. Grown to 40×17 the box takes the
/// whole line, a row from its choices and the shadow's, and Enter runs.
#[test]
fn x4q_a_box_too_short_even_with_its_lost_line_cut_says_what_is_lost() {
    let mut fx = Fx::new(open(EditId::Author, long_lost), long_lost, 40, 14);
    let l = fx.boxed("Fake author");
    let all = inside(&l);
    assert!(
        all.contains(super::dialogs::LOST_UNSHOWN),
        "{:#?}",
        rows(&l)
    );
    assert!(!all.contains(super::dialogs::TOO_SHORT), "{all}");
    assert_eq!(pen_of(&l, "the window is too"), error_pen());
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    fx.drv.resize(40.0 * CELL.x, 17.0 * CELL.y);
    fx.idle(2);
    shows_it_whole_and_runs(&fx.boxed("Fake author"));
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [QuickEnd::Run(_)]),
        "{:?}",
        fx.host.ends
    );
}

/// F-lost-line: the line that says why Run is off is never cut either. On a narrow grid (40×7)
/// too short for Drop with no line of what is lost, the box says [`super::dialogs::TOO_SHORT`]
/// whole, over two rows, in the error colour; Run is off and Enter edits nothing. The same cells
/// in a terminal.
#[test]
fn x4q_too_short_is_never_cut() {
    let mut fx = Fx::new(open(EditId::Drop, plain), plain, 40, 7);
    let l = fx.boxed("Plain drop");
    let all = inside(&l);
    assert!(
        all.contains(super::dialogs::TOO_SHORT),
        "cut:\n{:#?}",
        rows(&l)
    );
    assert_eq!(pen_of(&l, "the window is too short"), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "Run is off");
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
}

/// [`fake`]'s plan, its line of what is lost naming a Hangul branch: glyphs two cells wide.
fn hangul_lost(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(edit, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some("`기능` has 3 commits on no other branch".into());
    }
    Ok(p)
}

/// F-lost-line, round 1: Drop's line of what is lost names a Hangul branch, on a grid nine
/// columns wide — the box's inside one cell, where its two-cell glyphs cannot be drawn, though the
/// box stands whole on a tall grid (9×44): it does not run. Grown to 40×12, it runs.
#[test]
fn x4q_a_lost_glyph_wider_than_the_box_never_runs() {
    let mut fx = Fx::new(open(EditId::Drop, hangul_lost), hangul_lost, 9, 44);
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    fx.drv.resize(40.0 * CELL.x, 12.0 * CELL.y);
    fx.idle(2);
    let l = fx.boxed("Fake drop");
    assert!(
        inside(&l).contains("`기능` has 3 commits"),
        "{:#?}",
        rows(&l)
    );
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [QuickEnd::Run(_)]),
        "{:?}",
        fx.host.ends
    );
}

/// F-lost-line, round 1: a resize and an Enter in the same pass run nothing — the pass's box is
/// not the one the screen showed. Small to big (30×10, Run off, to 40×12, Run on): that Enter runs
/// nothing and the next runs. Big to small (40×12 to 30×10): that Enter runs nothing, nor does the
/// next, Run being off.
#[test]
fn x4q_a_resize_and_enter_in_one_pass_run_nothing() {
    let drop = || open(EditId::Drop, long_lost);
    let mut fx = Fx::new(drop(), long_lost, 30, 10);
    fx.drv.resize(40.0 * CELL.x, 12.0 * CELL.y);
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "small to big: {:?}", fx.host.ends);
    fx.idle(1);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [QuickEnd::Run(_)]),
        "{:?}",
        fx.host.ends
    );

    let mut fx = Fx::new(drop(), long_lost, 40, 12);
    fx.drv.resize(30.0 * CELL.x, 10.0 * CELL.y);
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "big to small: {:?}", fx.host.ends);
    fx.idle(1);
    fx.press(Key::Enter);
    assert!(fx.host.ends.is_empty(), "Run is off: {:?}", fx.host.ends);
}

// ---------------------------------------------------------------------------------------------
// The keyboard, and what runs.

/// Typing, Shift+Enter and Enter in one pass: the message holds the new line, but the screen
/// showed the plan before it, so that Enter runs nothing and the hint says the plan changed; the
/// next Enter runs exactly what was typed.
#[test]
fn x4q_typing_and_enter_in_one_pass_show_the_plan_before_it_runs() {
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.frame(vec![
        Event::Text("가".into()),
        key(Key::Enter, true, Modifiers::SHIFT),
        Event::Text("나".into()),
        down(Key::Enter),
    ]);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    let all = fx.shown("Fake reword");
    assert!(all.contains(super::dialogs::CHANGED), "{all}");
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [reword("가\n나third\n\nbody of third\n")]);

    // A plan that does not show the message (the real one's: it goes on stdin): the typed letter
    // is still not what the screen showed, so that Enter runs nothing either.
    let d = dialog(QuickDialog::open(
        EditId::Reword,
        &third(),
        None,
        &repo(),
        plain,
    ));
    let mut fx = Fx::new(d, plain, 100, 30);
    fx.frame(vec![Event::Text("x".into()), down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [reword("xthird\n\nbody of third\n")]);
}

/// Only what the screen showed runs, each in raw passes with none between: a refresh with another
/// plan in the pass of the Enter, and Enter in the dialog's first passes (nothing of it seen) run
/// nothing, and the next Enter runs what shows then.
#[test]
fn x4q_only_what_the_last_pass_painted_runs() {
    let mut fx = Fx::new(open(EditId::Drop, versioned), versioned, 100, 30);
    assert!(fx.shown("Fake drop").contains("planned on git 2.45.0"));
    fx.dialog_mut().set_repo(refreshed());
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "refresh: {:?}", fx.host.ends);
    assert!(fx.shown("Fake drop").contains("planned on git 2.46.0"));
    fx.raw(vec![down(Key::Enter)]);
    assert_eq!(fx.host.ends.len(), 1, "the plan shown runs");

    let mut fx = Fx::unseen(open(EditId::Drop, fake), fake, 100, 30);
    fx.raw(vec![down(Key::Enter)]);
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "first passes: {:?}", fx.host.ends);
    fx.raw(vec![down(Key::Enter)]);
    assert_eq!(fx.host.ends.len(), 1);
}

/// An option in one pass and Enter in the next: that frame painted the old plan beside the new
/// choice, so nothing runs; the next Enter runs the new one.
#[test]
fn x4q_an_option_then_enter_in_the_next_pass_runs_nothing() {
    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 30);
    fx.focus(choice_id(planner::committer_id(), 1));
    fx.raw(space());
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "the old plan: {:?}", fx.host.ends);
    fx.raw(vec![down(Key::Enter)]);
    match &fx.host.ends[..] {
        [QuickEnd::Run(Edit::Quick(Quick::Author { author, .. }))] => {
            assert_eq!(author.committer, CommitterDate::Now)
        }
        other => panic!("{other:?}"),
    }
}

/// A pass the host did not print is never what the owner saw: printed with plan A, a refresh's
/// plan B in a pass not printed, then Enter runs nothing; once B is printed, Enter runs it. A pass
/// not printed that changes nothing keeps what shows: Enter after it runs.
#[test]
fn x4q_a_pass_not_printed_was_never_seen() {
    let mut fx = Fx::new(open(EditId::Drop, versioned), versioned, 100, 30);
    fx.dialog_mut().set_repo(refreshed());
    fx.raw(vec![]);
    cells::set_presented(&fx.drv.ctx, false);
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "plan B unseen: {:?}", fx.host.ends);
    cells::set_presented(&fx.drv.ctx, true);
    fx.raw(vec![down(Key::Enter)]);
    assert_eq!(fx.host.ends.len(), 1);

    let mut fx = Fx::new(open(EditId::Drop, fake), fake, 100, 30);
    fx.raw(vec![]);
    cells::set_presented(&fx.drv.ctx, false);
    fx.raw(vec![down(Key::Enter)]);
    assert_eq!(fx.host.ends.len(), 1, "nothing changed: it runs");
}

/// Each Enter goes to what has the keyboard at its point of the pass: on Cancel it cancels;
/// `[Tab, Enter]` from Run presses Cancel and from the message runs (the Tab gave Run the
/// keyboard); Enter and Esc in one pass cancel; Shift+Enter is the message's new line.
#[test]
fn x4q_enter_goes_to_what_has_the_keyboard() {
    let d = || open(EditId::Reword, fake);
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.focus(planner::quick_cancel_id());
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel], "Enter on Cancel");

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.focus(planner::quick_run_id());
    fx.frame(vec![down(Key::Tab), down(Key::Enter)]);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel], "the Tab, then Enter");

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.frame(vec![down(Key::Tab), down(Key::Enter)]);
    assert_eq!(fx.host.ends, [reword("third\n\nbody of third\n")], "on Run");

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.frame(vec![down(Key::Enter), down(Key::Escape)]);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel]);

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.frame(vec![key(Key::Enter, true, Modifiers::SHIFT)]);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    let Edit::Quick(Quick::Reword { message, .. }) = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(
        message, "\nthird\n\nbody of third\n",
        "a new line at its start"
    );
}

/// egui moves the keyboard for a Shift+Tab on the next pass, and once a pass: `[Shift+Tab, Enter]`
/// from Run runs nothing and leaves the keyboard on the message, where the same keys in two passes
/// land; `[Tab, Tab, Enter]` from the message runs nothing (egui stops on Run).
#[test]
fn x4q_an_enter_egui_cannot_follow_is_dropped() {
    let d = || open(EditId::Reword, fake);
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.focus(planner::quick_run_id());
    fx.frame(vec![
        key(Key::Tab, true, Modifiers::SHIFT),
        down(Key::Enter),
    ]);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    assert_eq!(fx.focused(), Some(planner::quick_field(0)));

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.frame(vec![down(Key::Tab), down(Key::Tab), down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    assert_eq!(
        fx.focused(),
        Some(planner::quick_run_id()),
        "egui moved once"
    );
}

/// egui moves the keyboard for an arrow at the pass's end, where no field has it: `[→, Enter]`
/// and `[→, Space]` from a focused `[ Run ]` press nothing and leave the keyboard on Cancel. In a
/// field the arrows are its caret's: `[←, Enter]` in author's date field runs.
#[test]
fn x4q_an_arrow_moves_the_keyboard_only_outside_a_field() {
    for last in [vec![down(Key::Enter)], space()] {
        let mut fx = Fx::new(open(EditId::Drop, fake), fake, 100, 30);
        fx.focus(planner::quick_run_id());
        let mut events = vec![down(Key::ArrowRight)];
        events.extend(last.clone());
        fx.frame(events);
        assert!(fx.host.ends.is_empty(), "{last:?}: {:?}", fx.host.ends);
        assert_eq!(fx.focused(), Some(planner::quick_cancel_id()), "{last:?}");
    }
    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 30);
    fx.focus(planner::quick_field(2));
    fx.frame(vec![down(Key::ArrowLeft), down(Key::Enter)]);
    assert!(
        matches!(
            &fx.host.ends[..],
            [QuickEnd::Run(Edit::Quick(Quick::Author { .. }))]
        ),
        "{:?}",
        fx.host.ends
    );
}

/// A Space after a Shift+Tab in a pass that began on a text field is the field's blank (the kit
/// keeps any other control from pressing it): the message gets `a b` from
/// `[Shift+Tab, a, Space, b]`.
#[test]
fn x4q_a_space_after_a_shift_tab_in_a_field_is_typed() {
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    let mut events = vec![
        key(Key::Tab, true, Modifiers::SHIFT),
        Event::Text("a".into()),
    ];
    events.extend(space());
    events.push(Event::Text("b".into()));
    fx.frame(events);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    let Edit::Quick(Quick::Reword { message, .. }) = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(message, "a bthird\n\nbody of third\n");
}

/// The buttons take the kit's presses (F-kit-tab): `[Tab, Space]` from the message types the blank
/// there and presses nothing the Tab reaches; `[Space, Tab]` on a focused `[ Run ]` runs once and
/// never presses the Cancel the Tab reached.
#[test]
fn x4q_space_with_a_tab_presses_only_what_had_the_keyboard() {
    let d = || open(EditId::Reword, fake);
    let mut fx = Fx::new(d(), fake, 100, 30);
    let mut events = vec![down(Key::Tab)];
    events.extend(space());
    fx.frame(events);
    assert!(
        fx.host.ends.is_empty(),
        "Run not pressed: {:?}",
        fx.host.ends
    );
    assert_eq!(fx.focused(), Some(planner::quick_run_id()));
    let Edit::Quick(Quick::Reword { message, .. }) = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(
        message, " third\n\nbody of third\n",
        "the blank typed there"
    );

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.focus(planner::quick_run_id());
    let mut events = space();
    events.push(down(Key::Tab));
    fx.frame(events);
    assert_eq!(
        fx.host.ends,
        [reword("third\n\nbody of third\n")],
        "once, not Cancel"
    );
}

/// The pointer: a click on `[ Run ]` runs, on `[ Cancel ]` cancels, outside the box cancels.
#[test]
fn x4q_clicks_on_the_buttons_and_outside_the_box() {
    let d = || open(EditId::Drop, fake);
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.click("[ Run ]");
    assert_eq!(fx.host.ends.len(), 1, "{:?}", fx.host.ends);
    assert!(matches!(fx.host.ends[0], QuickEnd::Run(_)));
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.click("[ Cancel ]");
    assert_eq!(fx.host.ends, [QuickEnd::Cancel]);
    let mut fx = Fx::new(d(), fake, 100, 30);
    let frame = fx.host.covers[0];
    assert!(frame.x > 2, "room left of the box: {frame:?}");
    fx.drv.click(&mut fx.host, at_cell(1, frame.y + 2));
    fx.idle(1);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel], "a click outside it");
}

/// A dialog's fields open afresh, whatever an earlier quick edit's dialog left under the same ids:
/// the message with its caret at its start (the kit's rule for a message field), a one-line field
/// with its caret at its end (as a new field opens) — never where the last dialog's caret stood.
#[test]
fn x4q_a_dialog_s_fields_open_afresh() {
    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 30);
    fx.press(Key::Home);
    fx.press(Key::Escape);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel]);
    let grace = commit_by('c', Some('b'), "third", "Grace Hopper");
    fx.reopen(dialog(QuickDialog::open(
        EditId::Author,
        &grace,
        None,
        &repo(),
        fake,
    )));
    fx.frame(vec![Event::Text("!".into())]);
    let Edit::Quick(Quick::Author { author, .. }) = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(author.name, "Grace Hopper!", "typed at its end");

    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.press(Key::End);
    fx.press(Key::Escape);
    fx.reopen(open(EditId::Reword, fake));
    fx.frame(vec![Event::Text("x".into())]);
    let Edit::Quick(Quick::Reword { message, .. }) = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(message, "xthird\n\nbody of third\n", "typed at its start");

    // The next dialog in the very next pass, the message laid in the one before (the kit's own
    // fresh start is for a field it did not lay there): typed at its start all the same.
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.press(Key::End);
    fx.raw(vec![down(Key::Escape)]);
    assert_eq!(fx.host.ends, [QuickEnd::Cancel]);
    fx.host.dialog = Some(open(EditId::Reword, fake));
    fx.raw(vec![Event::Text("x".into())]);
    fx.idle(1);
    let Edit::Quick(Quick::Reword { message, .. }) = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(message, "xthird\n\nbody of third\n", "in the next pass");
}

/// A pass that did not draw the dialog (a viewer over it) showed something else: the first Enter
/// after such passes runs nothing, though nothing in the dialog changed, and the next one runs
/// what shows then (X4-quick round 1).
#[test]
fn x4q_a_pass_that_did_not_draw_the_dialog_was_never_seen() {
    let mut fx = Fx::new(open(EditId::Drop, fake), fake, 100, 30);
    fx.host.skip = 3;
    fx.idle(3);
    fx.raw(vec![down(Key::Enter)]);
    assert!(
        fx.host.ends.is_empty(),
        "under the viewer: {:?}",
        fx.host.ends
    );
    fx.raw(vec![down(Key::Enter)]);
    assert_eq!(fx.host.ends.len(), 1, "what shows now runs");

    // The viewer's last pass (Esc closing it) not printed, Enter in the next: the screen still
    // shows the viewer.
    let mut fx = Fx::new(open(EditId::Drop, fake), fake, 100, 30);
    fx.idle(1);
    fx.host.skip = 3;
    fx.idle(3);
    cells::set_presented(&fx.drv.ctx, false);
    fx.raw(vec![down(Key::Enter)]);
    assert!(
        fx.host.ends.is_empty(),
        "the viewer showed: {:?}",
        fx.host.ends
    );
    cells::set_presented(&fx.drv.ctx, true);
    fx.raw(vec![down(Key::Enter)]);
    assert_eq!(fx.host.ends.len(), 1, "once the dialog was printed");
}

/// A refresh that changes only the title, or only the line of what is lost, is another plan
/// shown: Enter in its pass runs nothing; the next runs it.
#[test]
fn x4q_a_refresh_of_only_the_title_or_the_lost_line_runs_nothing() {
    for (planner, says) in [
        (titled as EditPlanner, "Fake drop on git 2.46.0"),
        (lost_on, "drop loses this on git 2.46.0"),
    ] {
        let mut fx = Fx::new(open(EditId::Drop, planner), planner, 100, 30);
        fx.dialog_mut().set_repo(refreshed());
        fx.raw(vec![down(Key::Enter)]);
        assert!(fx.host.ends.is_empty(), "{says}: {:?}", fx.host.ends);
        assert!(boxed(&fx.drv, says).is_some(), "{says} shows");
        fx.raw(vec![down(Key::Enter)]);
        assert_eq!(fx.host.ends.len(), 1, "{says}");
    }
}

/// A pass copies no message: Reword of a 1 MiB message, ten idle passes, copies none of it (what
/// the screen showed is a revision, not a copy); a typed letter copies it once, into the edit.
#[test]
fn x4q_idle_passes_copy_no_message() {
    let mut big = third();
    big.message = "0123456789abcde\n".repeat(1 << 16);
    let len = big.message.len();
    assert_eq!(len, 1 << 20);
    let d = dialog(QuickDialog::open(
        EditId::Reword,
        &big,
        Some(&second()),
        &repo(),
        plain,
    ));
    let mut fx = Fx::new(d, plain, 100, 30);
    planner::copied();
    fx.idle(10);
    assert_eq!(planner::copied(), 0, "ten idle passes");
    fx.frame(vec![Event::Text("x".into())]);
    assert_eq!(planner::copied(), len + 1, "one copy into the edit");
}

/// A dialog's fields open afresh in all of their state, not only the caret: a selection made in
/// the last dialog under the same ids is gone (Cmd/Ctrl+A, Esc, the next dialog in the very next
/// pass, `x` typed: the prefill and the `x`), and so is its undo (Cmd/Ctrl+Z in the next dialog
/// keeps its prefill).
#[test]
fn x4q_a_dialog_s_fields_open_afresh_whole() {
    let all = testkit::command(false);
    let other = || {
        dialog(QuickDialog::open(
            EditId::Reword,
            &second(),
            None,
            &repo(),
            fake,
        ))
    };
    let message = |fx: &Fx| match fx.draft() {
        Edit::Quick(Quick::Reword { message, .. }) => message,
        other => panic!("{other:?}"),
    };
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.drv.key(&mut fx.host, Key::A, all);
    fx.raw(vec![down(Key::Escape)]);
    fx.host.dialog = Some(other());
    fx.raw(vec![Event::Text("x".into())]);
    fx.idle(1);
    assert_eq!(message(&fx), "xsecond\n\nbody of second\n", "no selection");

    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.frame(vec![Event::Text("abc".into())]);
    fx.raw(vec![down(Key::Escape)]);
    fx.host.dialog = Some(other());
    fx.raw(vec![key(Key::Z, true, all)]);
    fx.idle(1);
    assert_eq!(
        message(&fx),
        "second\n\nbody of second\n",
        "nothing to undo"
    );

    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 30);
    fx.frame(vec![Event::Text("x".into())]);
    fx.press(Key::Escape);
    let grace = commit_by('c', Some('b'), "third", "Grace Hopper");
    fx.reopen(dialog(QuickDialog::open(
        EditId::Author,
        &grace,
        None,
        &repo(),
        fake,
    )));
    fx.drv.key(&mut fx.host, Key::Z, all);
    let Edit::Quick(Quick::Author { author, .. }) = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(author.name, "Grace Hopper", "a one-line field's undo too");
}

/// Hangul composed through an input method (egui's preedit, then its commit): the message holds
/// exactly what was committed, and the Enter that commits the composition — in the commit's pass,
/// or while it is composing — runs nothing; the next Enter runs it.
#[test]
fn x4q_an_enter_that_commits_a_composition_runs_nothing() {
    let preedit = |text: &str| {
        Event::Ime(egui::ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    };
    let commit = |text: &str| Event::Ime(egui::ImeEvent::Commit(text.into()));
    let message = |fx: &Fx| match fx.draft() {
        Edit::Quick(Quick::Reword { message, .. }) => message,
        other => panic!("{other:?}"),
    };
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    for text in ["ㅎ", "하", "한"] {
        fx.frame(vec![preedit(text)]);
    }
    fx.press(Key::Enter);
    assert!(
        fx.host.ends.is_empty(),
        "while composing: {:?}",
        fx.host.ends
    );
    fx.frame(vec![commit("한"), down(Key::Enter)]);
    assert!(
        fx.host.ends.is_empty(),
        "the committing Enter: {:?}",
        fx.host.ends
    );
    let done = "한third\n\nbody of third\n";
    assert_eq!(message(&fx), done, "exactly what was committed");
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [reword(done)]);

    // A composition the keyboard left without its commit is over: Enter on Run runs what shows.
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.frame(vec![preedit("가")]);
    fx.focus(planner::quick_run_id());
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [reword("가third\n\nbody of third\n")]);

    // An empty preedit or commit with no composition (Wayland's, as the IME is allowed or its
    // cursor area set) is no composition: egui ignores it, and Enter runs.
    for empty in [preedit(""), commit("")] {
        let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
        fx.frame(vec![empty.clone(), down(Key::Enter)]);
        assert_eq!(
            fx.host.ends,
            [reword("third\n\nbody of third\n")],
            "{empty:?}"
        );
    }

    // Composed and committed in one pass with its Enter: nothing runs, nothing is doubled.
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.frame(vec![
        preedit("ㄱ"),
        preedit("가"),
        commit("가"),
        down(Key::Enter),
    ]);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    assert_eq!(message(&fx), "가third\n\nbody of third\n");
}

fn preedit(text: &str) -> Event {
    Event::Ime(egui::ImeEvent::Preedit {
        text: text.into(),
        active_range_chars: None,
    })
}

/// The author's name a run returned.
fn ran_author(fx: &Fx) -> String {
    match &fx.host.ends[..] {
        [QuickEnd::Run(Edit::Quick(Quick::Author { author, .. }))] => author.name.clone(),
        other => panic!("{other:?}"),
    }
}

/// A composition ends with a click — it interrupts the input method, which then sends only
/// winit's `Disabled`, which egui-winit drops: no event reaches egui — so Enter runs what shows
/// (X4-quick fix-check): Reword, `가` composed, a click on the message's own cells.
#[test]
fn x4q_a_click_in_the_field_ends_a_composition() {
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    fx.frame(vec![preedit("가")]);
    let at = place(&fx.boxed("Fake reword"), "가third");
    fx.drv.click(&mut fx.host, at_cell(at.x + 3, at.y));
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [reword("가third\n\nbody of third\n")]);
}

/// Author: composed in Name, a click into Email ends it, Enter runs.
#[test]
fn x4q_a_click_into_another_field_ends_a_composition() {
    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 30);
    fx.frame(vec![preedit("가")]);
    let at = place(&fx.boxed("Fake author"), "ada@example.com");
    fx.drv.click(&mut fx.host, at_cell(at.x + 1, at.y));
    fx.press(Key::Enter);
    assert_eq!(ran_author(&fx), "Ada가");
}

/// Author: composed in Name, the keyboard moved to Email without a click ends it too, Enter runs.
#[test]
fn x4q_the_keyboard_leaving_the_composing_field_ends_it() {
    let mut fx = Fx::new(open(EditId::Author, fake), fake, 100, 30);
    fx.frame(vec![preedit("가")]);
    fx.focus(planner::quick_field(1));
    fx.press(Key::Enter);
    assert_eq!(ran_author(&fx), "Ada가");
}

/// A frame of two passes, egui's discarded one first (`request_discard`): both are told the same
/// screen, and what the frame showed is its last pass's painting — typed into in the first pass,
/// the next frame's Enter runs what the second painted (X4-quick fix-check).
#[test]
fn x4q_a_frame_s_discarded_pass_and_its_last() {
    let mut fx = Fx::new(open(EditId::Reword, fake), fake, 100, 30);
    let passes = fx.host.passes;
    fx.host.discard = true;
    fx.raw(vec![Event::Text("x".into())]);
    fx.host.discard = false;
    assert_eq!(fx.host.passes, passes + 2, "the frame ran two passes");
    let answers = fx.dialog_mut().answers();
    let n = answers.len();
    assert_eq!(
        answers[n - 2],
        answers[n - 1],
        "one answer a frame: {answers:?}"
    );
    assert!(answers[n - 1].is_some(), "{answers:?}");
    fx.raw(vec![down(Key::Enter)]);
    assert_eq!(fx.host.ends, [reword("xthird\n\nbody of third\n")]);
}

// ---------------------------------------------------------------------------------------------
// Through the terminal.

/// A terminal that sends its bursts of events back to back — each waiting while the next is
/// unread, so the backend prints only the last pass of a burst — one burst once the backend has
/// asked twice since the last (its pass is done and printed), then ends the run.
struct Bursts {
    bursts: std::collections::VecDeque<Vec<crossterm::event::Event>>,
    now: std::collections::VecDeque<crossterm::event::Event>,
    asked: usize,
    /// The dialog's ends so far, as the host left them, when each burst was sent.
    ends: std::rc::Rc<std::cell::Cell<usize>>,
    sent_at: std::rc::Rc<RefCell<Vec<usize>>>,
}

impl term::Tty for Bursts {
    fn raw(&mut self, _on: bool) -> std::io::Result<()> {
        Ok(())
    }
    fn size(&mut self) -> std::io::Result<(u16, u16)> {
        Ok((100, 30))
    }
    fn probe(&mut self) -> term::Probed {
        term::Probed {
            kitty: false,
            ambiguous: false,
            ..Default::default()
        }
    }
    fn drop_input(&mut self) {}
    fn next(
        &mut self,
        _wait: std::time::Duration,
    ) -> std::io::Result<Option<crossterm::event::Event>> {
        if let Some(ev) = self.now.pop_front() {
            return Ok(Some(ev));
        }
        self.asked += 1;
        assert!(self.asked < 20_000, "the script ran out without an end");
        if self.asked >= 3 {
            if let Some(burst) = self.bursts.pop_front() {
                self.sent_at.borrow_mut().push(self.ends.get());
                self.asked = 0;
                self.now.extend(burst);
                return Ok(self.now.pop_front());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        Ok(None)
    }
    fn pending(&mut self) -> std::io::Result<bool> {
        Ok(!self.now.is_empty())
    }
    fn stopped(&self) -> Option<i32> {
        (self.bursts.is_empty() && self.now.is_empty() && self.asked >= 3).then_some(libc::SIGTERM)
    }
}

/// [`Host`] in the terminal, saying how many ends it has.
struct InTerminal {
    host: Host,
    ends: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Window for InTerminal {
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.host.ui(ui);
        self.ends.set(self.host.ends.len());
    }

    fn ready(&self) -> bool {
        true
    }
}

/// `d` run in a terminal that sends `bursts`: the host's ends, and how many it had as each burst
/// was sent.
fn in_a_terminal(
    d: QuickDialog,
    planner: EditPlanner,
    bursts: Vec<Vec<crossterm::event::Event>>,
) -> (Vec<QuickEnd>, Vec<usize>) {
    let ends = std::rc::Rc::new(std::cell::Cell::new(0));
    let sent_at = std::rc::Rc::new(RefCell::new(Vec::new()));
    let tty = Bursts {
        bursts: bursts.into(),
        now: Default::default(),
        asked: 0,
        ends: ends.clone(),
        sent_at: sent_at.clone(),
    };
    let ctx = egui::Context::default();
    chrome::install(&ctx);
    let mut b = term::Backend::new(tty, std::io::sink(), ctx, true);
    let mut win = InTerminal {
        host: Host {
            dialog: Some(d),
            planner,
            ends: Vec::new(),
            covers: Vec::new(),
            skip: 0,
            discard: false,
            passes: 0,
        },
        ends,
    };
    let mut no_switch =
        |_: &mut term::Backend<Bursts, std::io::Sink>| panic!("no switch in this test");
    let end = b.run(&mut win, &mut no_switch).expect("the run");
    assert_eq!(end, term::End::Signal(libc::SIGTERM));
    let sent = sent_at.borrow().clone();
    (win.host.ends, sent)
}

/// The terminal prints no pass while input waits, and a pass it never printed was never seen:
/// Reword's message typed into and Enter in one read (`[x, a focus report, Enter]`) run nothing —
/// the screen still showed the message without the `x` — and the next Enter, after the new plan
/// was printed, runs it with the `x`.
#[test]
fn x4q_a_pass_the_terminal_never_printed_was_never_seen() {
    use crossterm::event::{Event as CEvent, KeyCode, KeyEvent, KeyModifiers};
    let press = |code| CEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let bursts = vec![
        vec![CEvent::FocusGained],
        vec![CEvent::FocusGained],
        vec![
            press(KeyCode::Char('x')),
            CEvent::FocusGained,
            press(KeyCode::Enter),
        ],
        vec![press(KeyCode::Enter)],
    ];
    let (ends, sent_at) = in_a_terminal(open(EditId::Reword, fake), fake, bursts);
    assert_eq!(sent_at, [0, 0, 0, 0], "nothing ran before the last Enter");
    assert_eq!(ends, [reword("xthird\n\nbody of third\n")]);
}

/// A click is two passes (its press and its release), and when they come in one read the press's
/// pass is not printed: a click on `[ Run ]` still runs, the screen showing exactly what it ran.
#[test]
fn x4q_a_click_on_run_in_one_read_of_the_terminal_runs() {
    use crossterm::event::{
        Event as CEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    let fx = Fx::new(open(EditId::Drop, fake), fake, 100, 30);
    let run = place(&fx.boxed("Fake drop"), "[ Run ]");
    let mouse = |kind| {
        CEvent::Mouse(MouseEvent {
            kind,
            column: run.x + 2,
            row: run.y,
            modifiers: KeyModifiers::NONE,
        })
    };
    let bursts = vec![
        vec![CEvent::FocusGained],
        vec![CEvent::FocusGained],
        vec![
            mouse(MouseEventKind::Down(MouseButton::Left)),
            mouse(MouseEventKind::Up(MouseButton::Left)),
        ],
    ];
    let (ends, _) = in_a_terminal(open(EditId::Drop, fake), fake, bursts);
    assert!(
        matches!(&ends[..], [QuickEnd::Run(Edit::Quick(Quick::Drop { .. }))]),
        "the click was refused: {ends:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// In the panel.

/// The git panel's quick edit dialog is one of its dialogs (`dialog_up`): the panel blanks the
/// cells it covers (`GitView::covered`, X4-graph's seam), and it stands over them in cells.
#[test]
fn x4q_the_panel_blanks_under_its_quick_dialog() {
    let mut view = super::tests::fixture_view();
    view.set_repo(repo());
    let mut fx = super::tests::Fx::new(1000.0, 600.0, view);
    let model = super::tests_s4::model();
    let asked = fx.host.view.open_edit(EditId::Reword, &oid('c'), &model);
    assert!(asked.is_empty(), "{asked:?}");
    assert!(fx.host.view.dialog_up(), "a dialog of the panel's");
    fx.idle();
    fx.idle();
    let grid = Grid::over(fx.host.rect);
    let covered = fx.host.view.covered(&grid);
    assert_eq!(covered.len(), 3, "the box and its shadow");
    let panel = super::tests_x4_graph::panel(&fx);
    let seen = panel.seen();
    for r in &covered {
        for y in r.top()..r.bottom() {
            for x in r.left()..r.right() {
                let s = &seen[usize::from(y)][usize::from(x)];
                assert_eq!(
                    (s.symbol.as_str(), s.bg),
                    (" ", Some(PALETTE.back)),
                    "({x}, {y})"
                );
            }
        }
    }
    let stood = covered[0].union(covered[1]).union(covered[2]);
    let boxes = cells::layers(&fx.drv.ctx);
    let l = (boxes.iter())
        .find(|l| l.buf.area == stood)
        .expect("the dialog in cells, where it said it stands");
    assert!(rows(l).join("\n").contains("Message"), "{:#?}", rows(l));
}

/// F-dialog-wrap: a quick edit's plan of 500 rows reaches the kit kept and shared: ten idle
/// passes — each laying the box out for its covers and its painting — copy, wrap and measure none
/// of its rows, and draw only those the box shows; the rows still show.
#[test]
fn x4q_a_long_plan_copies_no_rows_a_pass() {
    use crate::gui::browser::ops::dialog::work;
    fn long(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
        let mut p = fake(edit, repo)?;
        if let Some(c) = &mut p.confirm {
            c.changes = (0..500)
                .map(|k| format!("refs/heads/b{k:03}: 11111111 → 22222222, a line that wraps"))
                .collect();
        }
        Ok(p)
    }
    let mut fx = Fx::new(open(EditId::Reword, long), long, 100, 30);
    work::take();
    fx.idle(10);
    let done = work::take();
    assert_eq!((done.copied, done.measured), (0, 0), "{done:?}");
    assert!(done.drawn > 0 && done.drawn <= 10 * 30, "{done:?}");
    let shown = fx.shown("Fake reword");
    assert!(shown.contains("  refs/heads/b000: 11111111"), "{shown}");
}

// ---------------------------------------------------------------------------------------------
// F-wide-cut: in an ambiguous-wide terminal the line of what is lost prints whole, or the dialog
// does not run.

/// Drop's line of what is lost for two commits with Cyrillic subjects (`describe`'s form in
/// git/rebase.rs): at 60 columns (52 cells inside) its first row is 45 cells, 15 of them Cyrillic
/// letters — one cell each on the grid, two in a terminal that draws a glyph of ambiguous width
/// in two cells.
const CYRILLIC_DROPPED: &str =
    "2 commits dropped: cccccccc Исправить разбор, bbbbbbbb Ещё одна правка";

/// [`fake`]'s plan, its line of what is lost [`CYRILLIC_DROPPED`].
fn cyrillic_dropped(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(edit, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some(CYRILLIC_DROPPED.into());
    }
    Ok(p)
}

/// `d` on a `cols`×`rows` grid shown in an ambiguous-wide terminal from its first pass, laid out
/// twice.
fn wide(d: QuickDialog, planner: EditPlanner, cols: u16, rows: u16) -> Fx {
    let mut fx = Fx::unseen(d, planner, cols, rows);
    cells::set_ambiguous_wide(&fx.drv.ctx, true);
    fx.idle(2);
    fx
}

/// F-wide-cut, a quick edit's: in a terminal that draws a glyph of ambiguous width in two cells,
/// Drop of two commits with Cyrillic subjects at 60 columns prints its line of what is lost whole —
/// the Cyrillic letters laid in two cells each never cut a row with `~` — or does not run. Wrapped
/// by the cells that terminal lays it in, it stands whole there, and runs.
#[test]
fn x4q_a_cyrillic_lost_line_prints_whole_in_an_ambiguous_wide_terminal() {
    let mut fx = wide(
        open(EditId::Drop, cyrillic_dropped),
        cyrillic_dropped,
        60,
        30,
    );
    let l = fx.boxed("Fake drop");
    let frame = fx.host.covers[0];
    let printed = printed_inside(&fx.drv, frame);
    let runs = pen_of(&l, "[ Run ]") == text_pen();
    assert!(
        printed.contains(CYRILLIC_DROPPED) || !runs,
        "cut while Run is on:\n{:#?}",
        printed_wide(&fx.drv, frame)
    );
    assert!(runs, "Run is off:\n{:#?}", rows(&l));
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [QuickEnd::Run(_)]),
        "{:?}",
        fx.host.ends
    );
}

/// F-wide-cut, F-dialog-wrap: in an ambiguous-wide terminal too, a quick edit's plan of 500 rows
/// is kept, wrapped and judged once: ten idle passes — each laying the box out for its covers and
/// its painting, and asking whether the printer cuts a row of the plan — copy and measure none of
/// its rows (a pass measures a few hundred glyphs of the rest of the box, never the plan's 30,000),
/// and the box still runs.
#[test]
fn x4q_a_long_plan_measures_no_rows_a_pass_in_an_ambiguous_wide_terminal() {
    use crate::gui::browser::ops::dialog::work;
    fn long(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
        let mut p = fake(edit, repo)?;
        if let Some(c) = &mut p.confirm {
            c.changes = (0..500)
                .map(|k| format!("refs/heads/ветка{k:03}: 11111111 → 22222222, a line that wraps"))
                .collect();
        }
        Ok(p)
    }
    let mut fx = Fx::unseen(open(EditId::Reword, long), long, 100, 30);
    cells::set_ambiguous_wide(&fx.drv.ctx, true);
    fx.idle(2);
    work::take();
    cells::measured::take();
    fx.idle(10);
    let (done, glyphs) = (work::take(), cells::measured::take());
    assert_eq!((done.copied, done.measured), (0, 0), "{done:?}");
    assert!(
        glyphs < 10 * 2_000,
        "{glyphs} glyphs measured in ten passes"
    );
    let shown = fx.shown("Fake reword");
    assert!(shown.contains("  refs/heads/ветка000: 11111111"), "{shown}");
    assert_eq!(pen_of(&fx.boxed("Fake reword"), "[ Run ]"), text_pen());
}

// ---------------------------------------------------------------------------------------------
// F-box-jump: a row there only while the plan's reads are on their way (`not read yet: …`) is cut
// to the plan's width, never past the box, and never widens it: a box keeps the width its plan's
// rows that last gave it while it waits and as its reads land.

/// The first read [`two_reads`] waits for, as `rebase::plan` says a read not in: a line wider than
/// the widest box.
fn first_unread() -> String {
    let format = "%H%x00%P%x00%an%x00%ae%x00%at%x00%ct%x00%B";
    format!(
        "not read yet: git log -z --format={format} -n 2 {}",
        oid('c').as_str()
    )
}

/// The second: 74 cells.
fn second_unread() -> String {
    format!("not read yet: git cat-file commit {}", oid('c').as_str())
}

/// A planner that waits for two reads, as the real one waits for its own (`rebase::needs`): it
/// refuses with the first's line until a read is in, then with the second's, then plans as
/// [`plain`] — whose box is the nominal width.
fn two_reads(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    match repo.seen.reads.len() {
        0 => Err(Refused(first_unread())),
        1 => Err(Refused(second_unread())),
        _ => plain(edit, repo),
    }
}

/// [`repo`] holding `n` reads.
fn read_in(n: usize) -> Repo {
    let mut r = repo();
    for k in 0..n {
        r.seen.put(Need(vec![format!("read-{k}")]), Vec::new());
    }
    r
}

/// F-box-jump: Reword of a long message whose plan's reads land after it opens — `not read yet:`
/// a line wider than the widest box, then one of 74 cells, each cut to the plan's width, never
/// past the box, then the plan — keeps its box's width all the while (it was 80, 78, then 76
/// cells, and each change cut and laid the whole message again: 1.4 s a change for a mebibyte in a
/// debug build), and the passes the reads land in cut, lay and measure none of the message. Once
/// the plan has settled, idle passes lay none of it either: each draws the field's six rows alone
/// (a message field counts the graphemes it draws as cut too) and lays no glyph of it.
#[test]
fn f_box_jump_a_reword_keeps_its_width_as_its_reads_land() {
    use crate::gui::browser::ops::dialog::work;
    let mut long = third();
    long.message = format!("third\n\n{}", "0123456789abcde\n".repeat(1 << 14));
    let graphemes = long.message.len();
    let opened = QuickDialog::open(EditId::Reword, &long, Some(&second()), &repo(), two_reads);
    let mut fx = Fx::new(dialog(opened), two_reads, 100, 30);
    let shown = fx.shown("Reword");
    assert!(shown.contains("not read yet: git log"), "{shown}");
    let mut widths = vec![fx.host.covers[0].width];
    work::take();
    cells::measured::take();
    for n in 1..=2 {
        fx.dialog_mut().set_repo(read_in(n));
        fx.idle(2);
        widths.push(fx.host.covers[0].width);
    }
    let (done, measured) = (work::take(), cells::measured::take());
    let shown = fx.shown("Plain reword");
    assert!(shown.contains("git reword"), "the plan landed: {shown}");
    let most = graphemes / 10;
    assert!(
        done.cut < most && done.glyphs < most,
        "{done:?} for a message of {graphemes}"
    );
    assert!(measured < most, "{measured} graphemes measured");
    assert_eq!(widths, [76; 3], "the box as its reads land");
    // Settled: an idle pass draws the six rows the field shows, 73 cells' glyphs each at most.
    work::take();
    fx.idle(1);
    let one = work::take();
    fx.idle(10);
    let ten = work::take();
    assert!(one.cut <= 6 * 73, "{one:?}");
    assert_eq!((ten.cut, ten.glyphs), (10 * one.cut, 0), "{ten:?}");
}

/// [`plain`]'s plan once a read is in, its command line `command`; until then `not read yet: …` of
/// 74 cells (a refresh's snapshot holds no read).
fn once_read(edit: &Edit, repo: &Repo, command: String) -> Result<Plan, Refused> {
    if repo.seen.reads.is_empty() {
        return Err(Refused(second_unread()));
    }
    let mut p = plain(edit, repo)?;
    if let Some(c) = &mut p.confirm {
        c.commands = vec![command];
    }
    Ok(p)
}

/// [`once_read`] with a command line wider than the widest box and no blank to break it at: cut
/// over two rows, its first 76 cells, the box's widest.
fn path_once_read(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let branch = "feature/".repeat(10);
    once_read(
        edit,
        repo,
        format!("git {} refs/heads/{branch}", what(edit)),
    )
}

/// [`once_read`] with a command line of 90 cells in words: it wants the widest box, but broken at
/// its blanks its rows take 72 cells, so its box is the nominal one.
fn words_once_read(edit: &Edit, repo: &Repo) -> Result<Plan, Refused> {
    let words = "word ".repeat(16);
    once_read(
        edit,
        repo,
        format!("git {} {}", what(edit), words.trim_end()),
    )
}

/// F-box-jump: a box keeps the width its plan's rows gave it while a refresh's snapshot waits for
/// the plan's read again (`not read yet: …` of 74 cells, cut to the plan's width, never past the
/// box) and once it lands — 76 cells inside for a path cut over two rows, the nominal 72 for words
/// that want more but wrap within it: never 72 and back, never 74 and back — and those passes cut,
/// lay and measure none of the message.
#[test]
fn f_box_jump_a_plan_s_width_holds_while_its_reads_land_again() {
    use crate::gui::browser::ops::dialog::work;
    let mut long = third();
    long.message = format!("third\n\n{}", "0123456789abcde\n".repeat(1 << 14));
    let graphemes = long.message.len();
    let cases: [(EditPlanner, &str, u16); 2] = [
        (path_once_read, "  refs/heads/feature/feature/", 80),
        (words_once_read, "  git reword word word", 76),
    ];
    for (planner, run, width) in cases {
        let opened =
            QuickDialog::open(EditId::Reword, &long, Some(&second()), &read_in(1), planner);
        let mut fx = Fx::new(dialog(opened), planner, 100, 30);
        assert!(fx.shown("Plain reword").contains(run));
        let mut widths = vec![fx.host.covers[0].width];
        work::take();
        cells::measured::take();
        fx.dialog_mut().set_repo(repo());
        fx.idle(2);
        let waiting = fx.shown("Reword");
        assert!(waiting.contains("not read yet: git cat-file"), "{waiting}");
        widths.push(fx.host.covers[0].width);
        fx.dialog_mut().set_repo(read_in(1));
        fx.idle(2);
        assert!(fx.shown("Plain reword").contains(run));
        widths.push(fx.host.covers[0].width);
        let (done, measured) = (work::take(), cells::measured::take());
        let most = graphemes / 10;
        assert!(
            done.cut < most && done.glyphs < most,
            "{done:?} for a message of {graphemes}"
        );
        assert!(measured < most, "{measured} graphemes measured");
        assert_eq!(widths, [width; 3], "the box as it waits again:\n{waiting}");
    }
}

/// The line of a read that never lands ([`unread`]): Cyrillic in its first 72 cells — one cell each
/// on the grid, two in an ambiguous-wide terminal — and far longer than the widest box.
const UNREAD: &str = "not read yet: git ls-tree -r -z --name-only --full-tree \
    cccccccc -- Документы/отчёты/2026/ноябрь/итоги-квартала/черновик-первый-второй-третий.txt \
    and the rest of the read's words, which no box shows";

/// A planner that waits for a read that never lands: [`UNREAD`].
fn unread(_: &Edit, _: &Repo) -> Result<Plan, Refused> {
    Err(Refused(UNREAD.into()))
}

/// The inside of the dialog's row that holds `text`, its frame and margins left out.
fn inside_row(shown: &str, text: &str) -> String {
    let row = (shown.lines().find(|r| r.contains(text)))
        .unwrap_or_else(|| panic!("no row with {text:?} in {shown}"));
    row.trim().trim_matches('║').trim().to_string()
}

/// F-box-jump: a plan's `not read yet: …` longer than the box is cut to the plan's width, never
/// past the box — the kit's cut, `…` its last cell, one row — and never widens it: the box is as
/// wide as the rest of it wants, the nominal 72 cells inside. In an ambiguous-wide terminal it is
/// cut by the cells that terminal lays it in, so it prints whole there. Run is off, and Enter runs
/// nothing.
#[test]
fn f_box_jump_a_long_unread_row_is_cut_and_never_widens_the_box() {
    use crate::gui::browser::ops::dialog as kit;
    let mut cut = vec![];
    for wide in [false, true] {
        let mut fx = Fx::unseen(open(EditId::Reword, unread), unread, 100, 30);
        cells::set_ambiguous_wide(&fx.drv.ctx, wide);
        fx.idle(2);
        let frame = fx.host.covers[0];
        let shown = fx.shown("Reword");
        assert_eq!(frame.width, 76, "wide {wide}: {shown}");
        assert!(
            !shown.contains("which no box shows"),
            "wide {wide}: {shown}"
        );
        let row = inside_row(&shown, "not read yet: ");
        assert!(row.ends_with('…'), "wide {wide}: {row:?}");
        assert!(kit::width_in(&row, wide) <= 72, "wide {wide}: {row:?}");
        assert!(kit::width_in(&row, wide) >= 70, "cut at the width: {row:?}");
        if wide {
            let printed = printed_inside(&fx.drv, frame);
            let start = row.trim_end_matches('…');
            assert!(printed.contains(start), "{start:?} cut in {printed}");
        }
        assert_eq!(pen_of(&fx.boxed("Reword"), "[ Run ]"), weak_pen());
        fx.press(Key::Enter);
        fx.idle(1);
        assert!(fx.host.ends.is_empty(), "wide {wide}: {:?}", fx.host.ends);
        assert!(fx.host.dialog.is_some(), "still open");
        cut.push(row);
    }
    assert!(
        cut[1].len() < cut[0].len(),
        "fewer letters where each takes two: {cut:?}"
    );
}
