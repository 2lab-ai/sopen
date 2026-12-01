//! X4-dialogs' tests (10 §17): an action's dialog in cells through the kit (03 §7, §8.1, §8.3) —
//! the line of what is lost, the options, the plan that scrolls, the buttons — for 03 §7.6–§7.7's
//! forms, a restore's entries and every dialog without options.
//!
//! Each dialog stands in a host that lays a screen of cells under it and blanks what the dialog
//! says it covers first ([`ActionDialog::covers`]), so a terminal (`term::compose` of the pass's
//! layers) shows the window's cells exactly. No git runs: every dialog is given a planner of the
//! test's own. Keys and clicks go through the test kit, several in one pass where it matters.

use super::dialogs::{self, ActionDialog, DialogEnd, Opened, Planner, Prefill};
use super::menu::Target;
use super::tests_s3::repo;
use crate::git::actions::{
    Action, ActionId, ConfigScope, Confirmation, Need, Overwrite, Plan, Proceed, PushOptions,
    Refused, Remote, RemoteChange, Repo, Step,
};
use crate::git::backup::{RestoreEntry, RestoreHow, Subject, Value};
use crate::git::model::{
    BackupKind, BackupRef, Change, ObjectType, Oid, RefKind, RefLabel, StashRow, StatusEntry,
    StatusState,
};
use crate::gui::browser::ops::dialog::choice_id;
use crate::gui::cells::{self, Buffer, Cells, Grid, Layer, Pen, Position};
use crate::gui::chrome::{self, PALETTE};
use crate::gui::term;
use crate::gui::testkit::{self, Driver};
use crate::gui::Window;
use eframe::egui::{self, Color32, Event, Key, Modifiers, Pos2};
use std::cell::RefCell;
use std::sync::Arc;

use ActionId as A;

const CELL: egui::Vec2 = chrome::CELL;

// ---------------------------------------------------------------------------------------------
// Fixtures.

fn oid(c: char) -> Oid {
    Oid::parse(&c.to_string().repeat(40)).expect("a hex digit")
}

fn changed(path: &str) -> StatusEntry {
    StatusEntry {
        path: path.into(),
        old_path: None,
        state: StatusState::Changed {
            staged: Some(Change::Modified),
            unstaged: None,
        },
        lossy: false,
    }
}

fn conflict(path: &str) -> StatusEntry {
    StatusEntry {
        path: path.into(),
        old_path: None,
        state: StatusState::Conflict("UU".into()),
        lossy: false,
    }
}

/// The fixture repository with a staged Hangul file, a staged and an unstaged one, and a second,
/// Hangul-named remote.
fn dirty() -> Repo {
    let mut r = repo();
    let mut unstaged = changed("u.txt");
    unstaged.state = StatusState::Changed {
        staged: None,
        unstaged: Some(Change::Modified),
    };
    let mut new = changed("n.txt");
    new.state = StatusState::Untracked;
    r.status.entries = vec![changed("문서.txt"), changed("b.txt"), unstaged, new];
    r.remotes.push("백업".into());
    r
}

fn label(refname: &str, kind: RefKind) -> RefLabel {
    RefLabel {
        object: oid('b'),
        object_type: ObjectType::Commit,
        peeled: None,
        refname: refname.into(),
        kind,
        upstream: None,
        track: String::new(),
        lossy: false,
    }
}

fn remote_label(name: &str) -> RefLabel {
    label(&format!("refs/remotes/{name}"), RefKind::RemoteBranch)
}

fn local(name: &str) -> RefLabel {
    label(&format!("refs/heads/{name}"), RefKind::LocalBranch)
}

fn stash_row() -> StashRow {
    StashRow {
        oid: oid('d'),
        base: oid('a'),
        index: Some(oid('8')),
        untracked: None,
        selector: "stash@{0}".into(),
        commit_time: 1_794_389_040,
        subject: "WIP on main: first".into(),
    }
}

thread_local! {
    /// Every action a test's planner was asked for, in order (each test runs on its own thread).
    static ASKED: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

fn asked() -> Vec<Action> {
    ASKED.with(|a| a.borrow().clone())
}

fn plan(confirm: Option<Confirmation>, steps: Vec<Step>) -> Plan {
    Plan {
        confirm,
        backups: Vec::new(),
        message: String::new(),
        steps,
        changes_files: false,
    }
}

/// A planner whose every plan has a confirmation naming the action in each part.
fn fake(action: &Action, _: &Repo) -> Result<Plan, Refused> {
    ASKED.with(|a| a.borrow_mut().push(action.clone()));
    let id = action.id().as_str();
    let confirm = Confirmation {
        title: format!("Fake {id}"),
        loses: Some(format!("{id} loses this")),
        changes: vec![format!("{id}: 11111111 → 22222222")],
        backups: vec![format!("heads/{id}")],
        commands: vec![format!("git {id}")],
        notes: vec![format!("{id} note")],
    };
    Ok(plan(Some(confirm), Vec::new()))
}

/// A planner that refuses everything (03 §8.6).
fn refuse(action: &Action, _: &Repo) -> Result<Plan, Refused> {
    ASKED.with(|a| a.borrow_mut().push(action.clone()));
    Err(Refused("an ignored file is in the way: build/out.o".into()))
}

/// [`fake`]'s plan, deleting a branch on a remote (03 §8.4).
fn overwrite(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    p.steps = vec![Step::Remote(RemoteChange {
        remote: "origin".into(),
        refname: "refs/heads/feature".into(),
        change: Overwrite::Delete,
        options: PushOptions {
            set_upstream: false,
            no_verify: false,
        },
    })];
    Ok(p)
}

/// A planner whose confirmation runs 40 commands, the first far longer than a row.
fn long(action: &Action, _: &Repo) -> Result<Plan, Refused> {
    let mut commands: Vec<String> = (1..=40).map(|k| format!("git step {k:02}")).collect();
    commands[0] = format!("git first {}", "word ".repeat(30).trim_end());
    let confirm = Confirmation {
        title: format!("Long {}", action.id().as_str()),
        loses: None,
        changes: Vec::new(),
        backups: Vec::new(),
        commands,
        notes: Vec::new(),
    };
    Ok(plan(Some(confirm), Vec::new()))
}

fn dialog(opened: Opened) -> ActionDialog {
    match opened {
        Opened::Dialog(d) => *d,
        other => panic!("not a dialog: {other:?}"),
    }
}

fn open(id: ActionId, target: Target, repo: &Repo, planner: Planner) -> ActionDialog {
    dialog(ActionDialog::open(
        id,
        &target,
        repo,
        &Prefill::default(),
        planner,
    ))
}

// ---------------------------------------------------------------------------------------------
// The host: a screen of cells, the dialog over it.

struct Host {
    dialog: Option<ActionDialog>,
    planner: Planner,
    ends: Vec<DialogEnd>,
    /// What the dialog said it covers, last pass.
    covers: Vec<Cells>,
}

impl Window for Host {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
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
        let wide = cells::ambiguous_wide(&ctx);
        self.covers = (self.dialog.as_ref()).map_or(Vec::new(), |d| d.covers(&grid, wide));
        for c in &self.covers {
            cells::fill(&mut under, *c, body);
        }
        cells::paint(ui.painter(), grid.origin, &under, None);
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
    fn new(d: ActionDialog, planner: Planner, cols: u16, rows: u16) -> Fx {
        Fx::shown_in(d, planner, cols, rows, false)
    }

    /// `d` on a `cols`×`rows` grid shown in an ambiguous-wide terminal from its first pass
    /// (F-wide-cut), laid out twice.
    fn wide(d: ActionDialog, planner: Planner, cols: u16, rows: u16) -> Fx {
        Fx::shown_in(d, planner, cols, rows, true)
    }

    /// `d` on a `cols`×`rows` grid, shown in an ambiguous-wide terminal or not (`wide`), laid out
    /// twice.
    fn shown_in(d: ActionDialog, planner: Planner, cols: u16, rows: u16, wide: bool) -> Fx {
        let mut fx = Fx {
            drv: Driver::new(f32::from(cols) * CELL.x, f32::from(rows) * CELL.y),
            host: Host {
                dialog: Some(d),
                planner,
                ends: Vec::new(),
                covers: Vec::new(),
            },
        };
        cells::set_ambiguous_wide(&fx.drv.ctx, wide);
        fx.idle(2);
        fx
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

    fn dialog_mut(&mut self) -> &mut ActionDialog {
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

    /// A click on the first cell of `text` in the dialog titled `title`: a choice right after its
    /// row's label is one run with it, so the exact text queries cannot find it alone.
    fn click_in(&mut self, title: &str, text: &str) {
        let at = place(&self.boxed(title), text);
        self.drv.click(&mut self.host, at_cell(at.x, at.y));
        self.idle(1);
    }

    fn draft(&self) -> Action {
        self.host
            .dialog
            .as_ref()
            .expect("still open")
            .draft()
            .clone()
    }

    /// The dialog's layer: the one whose rows hold `title`.
    fn boxed(&self, title: &str) -> Arc<Layer> {
        boxed(&self.drv, title).unwrap_or_else(|| panic!("no layer titled {title:?}"))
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
// The Commit dialog (03 §7.6).

/// F7's Commit dialog in cells: its lost line, the message field (typed in Hangul) and the two
/// options as `[ ]` choices, the plan — what changes, the backups, the command lines (a heading's
/// lines two cells in), the notes — then `[ Run ]`, `[ Cancel ]` and the hint; the same cells in a
/// terminal, the caret in the message.
#[test]
fn x4d_the_commit_dialog_is_cells_in_both_backends() {
    let d = open(A::Commit, Target::Uncommitted, &dirty(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    fx.frame(vec![Event::Text("한글 메시지".into())]);
    let l = fx.boxed("Fake commit");
    let all = rows(&l).join("\n");
    for text in [
        "commit loses this",
        "Message",
        "한글 메시지",
        "[ ] Amend the last commit instead  [ ] Skip hooks",
        "Changes",
        "  commit: 11111111 → 22222222",
        "Backed up first, under refs/sopen-backup/<stamp>/",
        "  heads/commit",
        "Runs",
        "  git commit",
        "commit note",
        "[ Run ]  [ Cancel ]",
        "Enter runs · Esc cancels",
    ] {
        assert!(all.contains(text), "{text:?} not in the dialog:\n{all}");
    }
    assert_eq!(
        pen_of(&l, "한글 메시지"),
        field_pen(),
        "the message's cells"
    );
    assert_eq!(pen_of(&l, "Changes"), weak_pen(), "a heading");
    assert_eq!(pen_of(&l, "Enter runs"), weak_pen(), "the hint");
    assert_eq!(
        fx.draft(),
        Action::Commit {
            message: "한글 메시지".into(),
            amend: false,
            no_verify: false
        }
    );
    let screen = same_in_a_terminal(&fx.drv);
    let caret = screen.caret.expect("the message's caret");
    let typed = place(&l, "한글 메시지");
    assert_eq!(
        (caret.x, caret.y),
        (typed.right(), typed.y),
        "after the text"
    );
}

/// The parts stand in 03 §8.1's order: what is lost first, then the plan — what changes, the
/// backups, the commands, the notes — and §8.4's warning in the error colour, then the buttons
/// and the hint; a blank row between the parts (whole cells, 10 §6).
#[test]
fn x4d_the_parts_stand_in_order_and_the_warning_is_red() {
    let target = Target::Label(remote_label("origin/feature"));
    let d = open(A::DeleteRemoteBranch, target, &repo(), overwrite);
    let fx = Fx::new(d, overwrite, 100, 30);
    let l = fx.boxed("Fake delete-remote-branch");
    let warning = "deletes refs/heads/feature on origin, with a lease on the value read at Run";
    let order: Vec<u16> = [
        "delete-remote-branch loses this",
        "Changes",
        "Backed up first",
        "Runs",
        "delete-remote-branch note",
        warning,
        "[ Run ]",
        "Enter runs",
    ]
    .iter()
    .map(|t| place(&l, t).y)
    .collect();
    let mut sorted = order.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(order, sorted, "{:#?}", rows(&l));
    assert_eq!(pen_of(&l, warning), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    let lost = place(&l, "delete-remote-branch loses this").y;
    assert_eq!(place(&l, "Changes").y, lost + 2, "a blank row after it");
    same_in_a_terminal(&fx.drv);
}

/// `[ Run ]` is off — the weak colour, no click — while the plan refuses, the refusal in the error
/// colour; Enter then runs nothing, Esc cancels.
#[test]
fn x4d_run_is_off_while_the_plan_refuses() {
    let files = Target::Files(vec![changed("b.txt")]);
    let d = open(A::Discard, files, &dirty(), refuse);
    let mut fx = Fx::new(d, refuse, 100, 30);
    let l = fx.boxed("Discard changes");
    let why = "an ignored file is in the way: build/out.o";
    assert_eq!(pen_of(&l, why), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "off");
    fx.press(Key::Enter);
    fx.click("[ Run ]");
    assert!(fx.host.ends.is_empty(), "nothing runs: {:?}", fx.host.ends);
    fx.press(Key::Escape);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel]);
}

/// What the dialog covers is its box and its shadow, and the screen under it is blank there.
#[test]
fn x4d_the_dialog_covers_its_box_and_shadow() {
    let d = open(A::Stash, Target::Uncommitted, &dirty(), fake);
    let fx = Fx::new(d, fake, 100, 30);
    let l = fx.boxed("Fake stash");
    assert_eq!(
        fx.host.covers.len(),
        3,
        "the box and its shadow's two strips"
    );
    let frame = fx.host.covers[0];
    assert_eq!(
        cells::row_text(&l.buf, frame.y).0.chars().next(),
        Some('╔'),
        "the box's corner"
    );
    let under = cells::layers(&fx.drv.ctx)[0].clone();
    let seen = under.seen();
    for strip in &fx.host.covers[1..] {
        for y in strip.top()..strip.bottom() {
            for x in strip.left()..strip.right() {
                let cell = &seen[usize::from(y)][usize::from(x)].symbol;
                assert_eq!(cell, " ", "the screen blank under the shadow at {x},{y}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The keyboard.

/// Enter runs (03 §8.1) — but each Enter goes to what has the keyboard at that point of the pass:
/// on a focused button it is that button's press. `[Tab, Enter]` from Run presses Cancel (the Tab
/// came first), `[Enter, Tab]` runs.
#[test]
fn x4d_enter_presses_the_focused_button_in_the_pass_s_order() {
    let stash = Target::Stash(stash_row());
    let d = || open(A::StashDrop, stash.clone(), &repo(), fake);
    let mut fx = Fx::new(d(), fake, 100, 30);
    assert_eq!(fx.focused(), None, "no field: nothing has the keyboard");
    fx.focus(dialogs::cancel_id());
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel], "Enter on Cancel");

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.focus(dialogs::run_id());
    fx.frame(vec![down(Key::Tab), down(Key::Enter)]);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel], "the Tab, then Enter");

    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.focus(dialogs::run_id());
    fx.frame(vec![down(Key::Enter), down(Key::Tab)]);
    let ran = DialogEnd::Run {
        action: Action::StashDrop { stash: stash_row() },
        dont_ask_again: false,
    };
    assert_eq!(
        fx.host.ends,
        std::slice::from_ref(&ran),
        "Enter, then the Tab"
    );

    // `[Tab, Enter]` from the last button: the Tab leaves nothing with the keyboard in that pass
    // (egui hands it round on the next), so Enter is the dialog's and runs — as Run, where the
    // keyboard comes round to, would.
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.focus(dialogs::cancel_id());
    fx.frame(vec![down(Key::Tab), down(Key::Enter)]);
    assert_eq!(fx.host.ends, std::slice::from_ref(&ran), "round to Run");

    // Nothing focused: Enter runs.
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.press(Key::Enter);
    assert_eq!(fx.host.ends, [ran]);

    // Enter and Esc in one pass: it cancels.
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.frame(vec![down(Key::Enter), down(Key::Escape)]);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel]);
}

/// egui moves the keyboard for a Shift+Tab on the next pass and for an arrow at the pass's end:
/// an Enter after one in the same pass is dropped — `[Shift+Tab, Enter]` from Run, the first
/// control, and `[→, Enter]` from Run run nothing and leave the keyboard on Cancel, where the
/// same keys in two passes land; the next Enter cancels.
#[test]
fn x4d_an_enter_after_a_move_egui_makes_later_is_dropped() {
    let stash = Target::Stash(stash_row());
    for first in [key(Key::Tab, true, Modifiers::SHIFT), down(Key::ArrowRight)] {
        let what = format!("{first:?}");
        let d = open(A::StashDrop, stash.clone(), &repo(), fake);
        let mut fx = Fx::new(d, fake, 100, 30);
        fx.focus(dialogs::run_id());
        fx.frame(vec![first, down(Key::Enter)]);
        assert!(fx.host.ends.is_empty(), "{what}: {:?}", fx.host.ends);
        assert_eq!(fx.focused(), Some(dialogs::cancel_id()), "{what}");
        fx.press(Key::Enter);
        assert_eq!(fx.host.ends, [DialogEnd::Cancel], "{what}");
    }
    // In a field the arrows are the caret's: an Enter after one runs.
    let d = open(A::Stash, Target::Uncommitted, &dirty(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    assert_eq!(fx.focused(), Some(dialogs::field_id(0)));
    fx.frame(vec![down(Key::ArrowLeft), down(Key::Enter)]);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// A planner that shows its action whole in its command line, so a plan says what runs.
fn literal(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.commands = vec![format!("{action:?}")];
    }
    Ok(p)
}

/// Only the plan on screen runs: Space on Fetch's "Prune" and Enter in one pass change the plan,
/// so nothing runs — the plan now shows the prune and the hint says it changed — and a click on
/// Run then runs it with the prune.
#[test]
fn x4d_a_pass_that_changes_the_plan_does_not_run() {
    let d = open(A::Fetch, Target::Repository, &dirty(), literal);
    let mut fx = Fx::new(d, literal, 100, 30);
    let l = fx.boxed("Fake fetch");
    assert!(rows(&l).join("\n").contains("prune: false"));
    fx.focus(choice_id(dialogs::row_id(0), 0));
    let mut events = space();
    events.push(down(Key::Enter));
    fx.frame(events);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    let l = fx.boxed("Fake fetch");
    let all = rows(&l).join("\n");
    assert!(
        all.contains("Fetch { prune: true, prune_tags: false }"),
        "{all}"
    );
    assert!(all.contains(dialogs::CHANGED), "{all}");
    assert_eq!(pen_of(&l, dialogs::CHANGED), text_pen());
    fx.click("[ Run ]");
    assert_eq!(
        fx.host.ends,
        [DialogEnd::Run {
            action: Action::Fetch {
                prune: true,
                prune_tags: false
            },
            dont_ask_again: false
        }]
    );
}

/// The read a plan waits for (a stand-in of `git::actions::needs`' words).
fn ls_files() -> Need {
    Need(vec!["ls-files".into(), "--others".into()])
}

/// A planner whose plan names the untracked files it reads, refused until that read is in, as the
/// real one waits for its reads (`not read yet`).
fn reads(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let read = repo
        .seen
        .get(&ls_files())
        .map(|o| String::from_utf8_lossy(o).to_string());
    let Some(read) = read else {
        return Err(Refused("not read yet: git ls-files --others".into()));
    };
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.changes = vec![format!("removes {}", read.trim())];
    }
    Ok(p)
}

fn with_read(files: &str) -> Repo {
    let mut r = dirty();
    r.seen.put(ls_files(), files.as_bytes().to_vec());
    r
}

/// Fix-check: what runs is what the last pass painted — the frame the owner saw — never only this
/// pass's layout. Each in raw passes, none between: a refresh in the pass of an Enter (its plan
/// another), reads landing in it (the frame before said `not read yet`, Run off), an option in one
/// pass and Enter in the next (that frame painted the old plan beside the new `[X]`), and Enter in
/// the dialog's first passes (nothing of it seen) — each runs nothing, and the next Enter runs
/// what shows then.
fn ran(fx: &Fx) -> bool {
    matches!(&fx.host.ends[..], [DialogEnd::Run { .. }])
}

#[test]
fn x4d_only_what_the_last_pass_painted_runs_a_refresh_in_the_pass() {
    // A refresh with another plan, in the pass of the Enter.
    let d = open(A::Clean, Target::Uncommitted, &with_read("a.txt"), reads);
    let mut fx = Fx::new(d, reads, 100, 30);
    assert!(rows(&fx.boxed("Fake clean"))
        .join("\n")
        .contains("removes a.txt"));
    fx.dialog_mut().set_repo(with_read("a.txt b.txt"));
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "refresh: {:?}", fx.host.ends);
    assert!(rows(&fx.boxed("Fake clean"))
        .join("\n")
        .contains("removes a.txt b.txt"));
    fx.raw(vec![down(Key::Enter)]);
    assert!(ran(&fx), "the plan shown: {:?}", fx.host.ends);
}

#[test]
fn x4d_only_what_the_last_pass_painted_runs_reads_landing_in_the_pass() {
    // Reads landing in the pass of the Enter: the frame before showed the refusal, Run off.
    let d = open(A::Clean, Target::Uncommitted, &dirty(), reads);
    let mut fx = Fx::new(d, reads, 100, 30);
    let l = fx.boxed("Remove untracked files");
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen());
    fx.dialog_mut().set_repo(with_read("a.txt"));
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "reads: {:?}", fx.host.ends);
    fx.raw(vec![down(Key::Enter)]);
    assert!(ran(&fx), "{:?}", fx.host.ends);
}

#[test]
fn x4d_only_what_the_last_pass_painted_runs_an_option_then_enter() {
    // An option in one pass, Enter in the next.
    let d = open(A::Fetch, Target::Repository, &dirty(), literal);
    let mut fx = Fx::new(d, literal, 100, 30);
    fx.focus(choice_id(dialogs::row_id(0), 0));
    fx.raw(space());
    fx.raw(vec![down(Key::Enter)]);
    assert!(
        fx.host.ends.is_empty(),
        "the frame showed the old plan: {:?}",
        fx.host.ends
    );
    fx.raw(vec![down(Key::Enter)]);
    assert!(
        matches!(
            &fx.host.ends[..],
            [DialogEnd::Run {
                action: Action::Fetch { prune: true, .. },
                ..
            }]
        ),
        "{:?}",
        fx.host.ends
    );
}

#[test]
fn x4d_only_what_the_last_pass_painted_runs_not_in_the_first_passes() {
    // Enter in the dialog's first passes: the first lays it out unseen, so the second's keys were
    // pressed with nothing of it on screen.
    let stash = Target::Stash(stash_row());
    let mut fx = Fx {
        drv: Driver::new(800.0, 480.0),
        host: Host {
            dialog: Some(open(A::StashDrop, stash, &repo(), fake)),
            planner: fake,
            ends: Vec::new(),
            covers: Vec::new(),
        },
    };
    fx.raw(vec![down(Key::Enter)]);
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "first passes: {:?}", fx.host.ends);
    fx.raw(vec![down(Key::Enter)]);
    assert!(ran(&fx), "{:?}", fx.host.ends);
}

/// `the plan changed` is said only while what shows can run: once the plan is refused again the
/// hint is the plain one.
#[test]
fn x4d_the_changed_hint_shows_only_while_run_is_on() {
    let d = open(A::Clean, Target::Uncommitted, &with_read("a.txt"), reads);
    let mut fx = Fx::new(d, reads, 100, 30);
    fx.dialog_mut().set_repo(with_read("a.txt b.txt"));
    fx.raw(vec![down(Key::Enter)]);
    fx.idle(1);
    let shown = rows(&fx.boxed("Fake clean")).join("\n");
    assert!(shown.contains(dialogs::CHANGED), "{shown}");
    fx.dialog_mut().set_repo(dirty());
    fx.idle(2);
    let shown = rows(&fx.boxed("Remove untracked files")).join("\n");
    assert!(shown.contains("not read yet"), "{shown}");
    assert!(!shown.contains(dialogs::CHANGED), "{shown}");
    assert!(shown.contains("Enter runs · Esc cancels"), "{shown}");
}

/// Fix-check: a Space after an arrow that moves the keyboard in the same pass presses nothing —
/// egui moves the keyboard at the pass's end, so the button or choice it leaves never takes it:
/// `[→, Space]` on a focused `[ Run ]` runs nothing and leaves the keyboard on Cancel; `[↑, Space]`
/// on Run, a choice above it, turns nothing.
#[test]
fn x4d_a_space_after_an_arrow_presses_nothing() {
    let stash = Target::Stash(stash_row());
    let d = open(A::StashDrop, stash, &repo(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    fx.focus(dialogs::run_id());
    let mut events = vec![down(Key::ArrowRight)];
    events.extend(space());
    fx.frame(events);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    assert_eq!(fx.focused(), Some(dialogs::cancel_id()));

    let d = open(A::Clean, Target::Uncommitted, &dirty(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    fx.focus(dialogs::run_id());
    let mut events = vec![down(Key::ArrowUp)];
    events.extend(space());
    fx.frame(events);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    assert_eq!(
        fx.draft(),
        Action::Clean { folders: true },
        "turned nothing"
    );
}

/// Review of X4-find: egui moves the keyboard once a pass (its last direction), so after a second
/// move every Enter and Space of the pass is dropped. `[Tab, Tab, Enter]` from the push URL field,
/// the field before Run, runs nothing (the two Tabs aimed past Run; egui stops on it); `[Tab, Tab,
/// Space]` from a focused Run presses nothing (egui stops on Cancel).
#[test]
fn x4d_after_two_moves_in_one_pass_enter_presses_nothing() {
    let prefill = Prefill {
        remotes: vec![Remote {
            name: "origin".into(),
            url: "https://example.com/x.git".into(),
            push_url: None,
        }],
        ..Prefill::default()
    };
    let opened = ActionDialog::open(A::EditRemote, &Target::Repository, &dirty(), &prefill, fake);
    let mut fx = Fx::new(dialog(opened), fake, 100, 30);
    fx.focus(dialogs::field_id(2));
    fx.frame(vec![down(Key::Tab), down(Key::Tab), down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    assert_eq!(fx.focused(), Some(dialogs::run_id()), "egui moved once");
}

#[test]
fn x4d_after_two_moves_in_one_pass_space_presses_nothing() {
    let stash = Target::Stash(stash_row());
    let mut fx = Fx::new(open(A::StashDrop, stash, &repo(), fake), fake, 100, 30);
    fx.focus(dialogs::run_id());
    let mut events = vec![down(Key::Tab), down(Key::Tab)];
    events.extend(space());
    fx.frame(events);
    assert!(fx.host.ends.is_empty(), "pressed: {:?}", fx.host.ends);
    assert_eq!(fx.focused(), Some(dialogs::cancel_id()), "egui moved once");
}

/// Review of X4-find: a Space after a Shift+Tab in a pass that began on a text field is the
/// field's blank — the kit keeps any other control from pressing it — so Commit's message gets
/// `a b` from `[Shift+Tab, a, Space, b]`.
#[test]
fn x4d_a_space_after_a_shift_tab_in_a_field_is_typed() {
    let d = open(A::Commit, Target::Uncommitted, &dirty(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    assert_eq!(fx.focused(), Some(dialogs::field_id(0)));
    let mut events = vec![
        key(Key::Tab, true, Modifiers::SHIFT),
        Event::Text("a".into()),
    ];
    events.extend(space());
    events.push(Event::Text("b".into()));
    fx.frame(events);
    let Action::Commit { message, .. } = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(message, "a b");
}

/// A terminal for [`x4d_a_pass_the_terminal_never_printed_was_never_seen`]: it sends its bursts
/// of events back to back — each waiting while the next is unread, so the backend prints only the
/// last pass of a burst — one burst once the backend has asked twice since the last (its pass is
/// done and printed), then ends the run.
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

/// Review of X4-find: the terminal prints no pass while input waits (`term::Backend::serve`), and
/// says so ([`cells::presented`]); a pass it never printed was never seen. Fetch's form, Prune
/// focused, then `[Space, a focus report, Enter]` back to back: the Space's and the report's
/// passes are not printed, so the Enter — whose pass would run what the report's pass laid out —
/// runs nothing; the next Enter, after the new plan was printed, runs it with the prune.
#[test]
fn x4d_a_pass_the_terminal_never_printed_was_never_seen() {
    use crossterm::event::{Event as CEvent, KeyCode, KeyEvent, KeyModifiers};
    let press = |code| CEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let ends = std::rc::Rc::new(std::cell::Cell::new(0));
    let sent_at = std::rc::Rc::new(RefCell::new(Vec::new()));
    let tty = Bursts {
        bursts: [
            vec![CEvent::FocusGained],
            vec![CEvent::FocusGained],
            vec![press(KeyCode::Tab)],
            vec![
                press(KeyCode::Char(' ')),
                CEvent::FocusGained,
                press(KeyCode::Enter),
            ],
            vec![press(KeyCode::Enter)],
        ]
        .into(),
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
            dialog: Some(open(A::Fetch, Target::Repository, &dirty(), literal)),
            planner: literal,
            ends: Vec::new(),
            covers: Vec::new(),
        },
        ends,
    };
    let mut no_switch =
        |_: &mut term::Backend<Bursts, std::io::Sink>| panic!("no switch in this test");
    let end = b.run(&mut win, &mut no_switch).expect("the run");
    assert_eq!(end, term::End::Signal(libc::SIGTERM));
    assert_eq!(
        *sent_at.borrow(),
        [0, 0, 0, 0, 0],
        "nothing ran before the last Enter"
    );
    assert_eq!(
        win.host.ends,
        [DialogEnd::Run {
            action: Action::Fetch {
                prune: true,
                prune_tags: false
            },
            dont_ask_again: false
        }]
    );
}

/// Review of X4-lists: what runs is compared with the painting of the last pass that reached the
/// screen, not thrown away when the pass before did not. A printed pass shows the dialog, a pass
/// the host did not print changes nothing, and Enter in the next pass runs — the screen still
/// shows exactly that dialog.
#[test]
fn x4d_an_unprinted_pass_that_changes_nothing_keeps_what_shows() {
    let stash = Target::Stash(stash_row());
    let mut fx = Fx::new(open(A::StashDrop, stash, &repo(), fake), fake, 100, 30);
    fx.raw(vec![]);
    cells::set_presented(&fx.drv.ctx, false);
    fx.raw(vec![down(Key::Enter)]);
    assert!(ran(&fx), "refused: {:?}", fx.host.ends);
}

/// The other side of the same rule: printed with plan A, then a pass the host did not print with
/// plan B (a refresh), then Enter: nothing runs — the screen shows A and the end is B; once B is
/// printed, Enter runs it.
#[test]
fn x4d_an_unprinted_pass_with_another_plan_runs_nothing() {
    let d = open(A::Clean, Target::Uncommitted, &with_read("a.txt"), reads);
    let mut fx = Fx::new(d, reads, 100, 30);
    assert!(rows(&fx.boxed("Fake clean"))
        .join("\n")
        .contains("removes a.txt"));
    fx.dialog_mut().set_repo(with_read("a.txt b.txt"));
    fx.raw(vec![]);
    cells::set_presented(&fx.drv.ctx, false);
    fx.raw(vec![down(Key::Enter)]);
    assert!(
        fx.host.ends.is_empty(),
        "ran plan B unseen: {:?}",
        fx.host.ends
    );
    cells::set_presented(&fx.drv.ctx, true);
    fx.raw(vec![down(Key::Enter)]);
    assert!(ran(&fx), "{:?}", fx.host.ends);
}

/// Review of X4-lists through the terminal: a click is two passes (the press and the release are
/// two events, `term_input`), and when they come together the press's pass is not printed — the
/// click on `[ Run ]` still runs, since the screen shows exactly the dialog it ran.
#[test]
fn x4d_a_click_on_run_in_one_read_of_the_terminal_runs() {
    use crossterm::event::{
        Event as CEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    let stash = Target::Stash(stash_row());
    let fx = Fx::new(
        open(A::StashDrop, stash.clone(), &repo(), fake),
        fake,
        100,
        30,
    );
    let run = place(&fx.boxed("Fake stash-drop"), "[ Run ]");
    let mouse = |kind| {
        CEvent::Mouse(MouseEvent {
            kind,
            column: run.x + 2,
            row: run.y,
            modifiers: KeyModifiers::NONE,
        })
    };
    let ends = std::rc::Rc::new(std::cell::Cell::new(0));
    let sent_at = std::rc::Rc::new(RefCell::new(Vec::new()));
    let tty = Bursts {
        bursts: [
            vec![CEvent::FocusGained],
            vec![CEvent::FocusGained],
            vec![
                mouse(MouseEventKind::Down(MouseButton::Left)),
                mouse(MouseEventKind::Up(MouseButton::Left)),
            ],
        ]
        .into(),
        now: Default::default(),
        asked: 0,
        ends: ends.clone(),
        sent_at,
    };
    let ctx = egui::Context::default();
    chrome::install(&ctx);
    let mut b = term::Backend::new(tty, std::io::sink(), ctx, true);
    let mut win = InTerminal {
        host: Host {
            dialog: Some(open(A::StashDrop, stash, &repo(), fake)),
            planner: fake,
            ends: Vec::new(),
            covers: Vec::new(),
        },
        ends,
    };
    let mut no_switch =
        |_: &mut term::Backend<Bursts, std::io::Sink>| panic!("no switch in this test");
    let end = b.run(&mut win, &mut no_switch).expect("the run");
    assert_eq!(end, term::End::Signal(libc::SIGTERM));
    assert!(
        matches!(&win.host.ends[..], [DialogEnd::Run { .. }]),
        "the click was refused: {:?}",
        win.host.ends
    );
}

/// A restore on a grid that cannot hold one row of each of its parts — the lost line, one entry,
/// one row of the plan, the buttons and the hint, and the blanks between — stands past its foot
/// though its entries scroll: it says so first, Run is off and Enter restores nothing, Esc still
/// cancels. On a taller window its entries scroll in a box that stands whole, and Enter runs.
#[test]
fn x4d_a_restore_taller_than_the_grid_never_runs() {
    // The fewest rows inside the box: the lost line, a blank, an entry, a blank, a row of the
    // plan, a blank, the buttons and the hint; its frame four more.
    let least: u16 = 8 + 4;
    let short = least - 1;
    let d = || restore_of(untracked(30));
    let mut fx = Fx::new(d(), fake, 100, short);
    let l = fx.boxed(dialogs::TOO_SHORT);
    assert_eq!(pen_of(&l, dialogs::TOO_SHORT), error_pen());
    assert!(
        fx.host.covers[0].bottom() >= short,
        "past the foot: {:?}",
        fx.host.covers
    );
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "restored: {:?}", fx.host.ends);
    fx.press(Key::Escape);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel]);
    // A row more and the box stands, its shadow's row cut.
    let fx = Fx::new(d(), fake, 100, least);
    let l = fx.boxed("Fake restore");
    assert!(
        !rows(&l).join("\n").contains(dialogs::TOO_SHORT),
        "{:#?}",
        rows(&l)
    );
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");

    let mut fx = Fx::new(d(), fake, 100, short);
    fx.drv.resize(800.0, 20.0 * CELL.y);
    fx.idle(2);
    let l = fx.boxed("Fake restore");
    stands_whole(&fx, &l);
    assert!(
        !rows(&l).join("\n").contains("dir/file29.txt"),
        "its entries scroll: {:#?}",
        rows(&l)
    );
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

// ---------------------------------------------------------------------------------------------
// F-restore-scroll: a restore's entries scroll.

/// A `files` restore of `n` untracked paths, `dir/fileNN.txt`: each absent now, none moved since
/// (so the dialog opens with every one chosen).
fn untracked(n: usize) -> Vec<RestoreEntry> {
    (0..n)
        .map(|k| RestoreEntry {
            subject: Subject::Path(format!("dir/file{k:02}.txt")),
            how: RestoreHow::Files,
            backup: None,
            before: Value::Object(oid('f')),
            now: Value::Absent,
            moved_since: false,
            chosen: false,
            replace: false,
        })
        .collect()
}

fn restore_of(entries: Vec<RestoreEntry>) -> ActionDialog {
    let stamp = "20261128T101500Z";
    dialog(ActionDialog::restore(
        stamp.into(),
        entries,
        None,
        &repo(),
        fake,
    ))
}

fn bar_pen() -> (Option<Color32>, Option<Color32>) {
    (Some(PALETTE.bar_text), Some(PALETTE.bar))
}

/// The symbol of cell (`x`, `y`) of the layer.
fn symbol_at(l: &Layer, x: u16, y: u16) -> String {
    let a = l.buf.area;
    l.seen()[usize::from(y - a.y)][usize::from(x - a.x)]
        .symbol
        .clone()
}

/// The entries the restore would run with now, each chosen or not.
fn chosen(fx: &Fx) -> Vec<bool> {
    match fx.draft() {
        Action::Restore { entries, .. } => entries.iter().map(|e| e.chosen).collect(),
        other => panic!("{other:?}"),
    }
}

/// The box stands whole on its grid, its shadow's row too: its corners and the strip under it.
fn stands_whole(fx: &Fx, l: &Layer) {
    let all = rows(l);
    assert!(
        all.first().is_some_and(|r| r.contains('╔')) && all.iter().any(|r| r.contains('╚')),
        "{all:#?}"
    );
    assert!(
        !fx.host.covers[2].is_empty(),
        "its shadow's row: {:?}",
        fx.host.covers
    );
    assert!(!all.join("\n").contains(dialogs::TOO_SHORT), "{all:#?}");
}

/// F-restore-scroll: a `files` restore of 40 untracked paths on an 80×25 grid — more entries than
/// the grid holds — stands whole, its entries scrolling in their part, a scroll bar beside them
/// on the box's right border; the lost line, the plan, `[ Run ]`, `[ Cancel ]` and the hint on
/// screen, Run on. ↓ moves the keyboard through the entries, the rows following it down to the
/// last; Space turns that one off and Enter runs the restore without it.
#[test]
fn x4d_a_restore_of_more_entries_than_the_grid_holds_scrolls_them() {
    let mut fx = Fx::new(restore_of(untracked(40)), fake, 80, 25);
    let l = fx.boxed("Fake restore");
    stands_whole(&fx, &l);
    let all = rows(&l).join("\n");
    for text in [
        "restore loses this",
        "[X] dir/file00.txt → ffffffff",
        "Changes",
        "[ Run ]",
        "[ Cancel ]",
        "Enter runs · Esc cancels",
    ] {
        assert!(all.contains(text), "{text:?} not in the dialog:\n{all}");
    }
    assert!(
        !all.contains("dir/file39.txt"),
        "the last one is below:\n{all}"
    );
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    let first = place(&l, "[X] dir/file00.txt");
    let border = fx.host.covers[0].right() - 1;
    assert_eq!(
        symbol_at(&l, border, first.y),
        "↑",
        "the entries' scroll bar"
    );

    fx.focus(choice_id(dialogs::row_id(0), 0));
    for _ in 0..39 {
        fx.press(Key::ArrowDown);
    }
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(39), 0)));
    let l = fx.boxed("Fake restore");
    let last = place(&l, "[X] dir/file39.txt → ffffffff");
    assert_eq!(
        pen_at(&l, last.x, last.y),
        bar_pen(),
        "the keyboard's entry shows"
    );
    assert!(!rows(&l).join("\n").contains("dir/file00.txt"), "scrolled");
    stands_whole(&fx, &l);
    fx.frame(space());
    let l = fx.boxed("Fake restore");
    assert!(
        rows(&l)
            .join("\n")
            .contains("[ ] dir/file39.txt → ffffffff"),
        "{:#?}",
        rows(&l)
    );
    let mut want = vec![true; 40];
    want[39] = false;
    assert_eq!(chosen(&fx), want);
    fx.press(Key::Enter);
    match &fx.host.ends[..] {
        [DialogEnd::Run {
            action: Action::Restore { entries, .. },
            ..
        }] => assert_eq!(entries.iter().map(|e| e.chosen).collect::<Vec<_>>(), want),
        other => panic!("{other:?}"),
    }
}

/// The wheel over a restore's entries scrolls them, three rows a notch, and leaves the plan's
/// rows as they were; the scroll bar's ↓ scrolls them a row. A click turns the entry drawn under
/// it, and none that is scrolled out: a click on the row above the entries, where the first was,
/// turns nothing.
#[test]
fn x4d_the_wheel_and_the_scroll_bar_scroll_a_restore_s_entries() {
    let mut fx = Fx::new(restore_of(untracked(40)), fake, 80, 25);
    let l = fx.boxed("Fake restore");
    let first = place(&l, "[X] dir/file00.txt");
    let plan = place(&l, "Changes");
    let plan_row = |l: &Layer| cells::row_text(&l.buf, plan.y).0;
    let plan_before = plan_row(&l);
    fx.drv
        .wheel(&mut fx.host, at_cell(first.x + 4, first.y + 1), -1.0);
    let l = fx.boxed("Fake restore");
    let all = rows(&l).join("\n");
    assert_eq!(place(&l, "[X] dir/file03.txt").y, first.y, "{all}");
    assert!(!all.contains("dir/file02.txt"), "{all}");
    assert_eq!(plan_row(&l), plan_before, "the plan's rows stay");
    // The scroll bar's ↓, at the entries' last row on the border.
    let border = fx.host.covers[0].right() - 1;
    let foot = (first.y..plan.y)
        .rev()
        .find(|&y| symbol_at(&l, border, y) == "↓")
        .expect("the entries' ↓");
    fx.drv.click(&mut fx.host, at_cell(border, foot));
    fx.idle(1);
    let l = fx.boxed("Fake restore");
    assert_eq!(
        place(&l, "[X] dir/file04.txt").y,
        first.y,
        "{:#?}",
        rows(&l)
    );
    // A click on the row above the entries turns nothing; one on an entry turns it and takes the
    // keyboard.
    let before = chosen(&fx);
    fx.drv
        .click(&mut fx.host, at_cell(first.x + 4, first.y - 1));
    fx.idle(1);
    assert_eq!(chosen(&fx), before, "nothing under that click");
    let at = place(&fx.boxed("Fake restore"), "[X] dir/file05.txt");
    fx.drv.click(&mut fx.host, at_cell(at.x + 4, at.y));
    fx.idle(1);
    let mut want = vec![true; 40];
    want[5] = false;
    assert_eq!(chosen(&fx), want, "the entry drawn there");
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(5), 0)));
    same_in_a_terminal(&fx.drv);
}

/// The entry with the keyboard is always one drawn: wheeled out of the rows, the keyboard goes to
/// the nearest that shows, so Space turns that one and nothing undrawn; Shift+Tab from `[ Run ]`
/// gives it to the last entry, which the rows then show.
#[test]
fn x4d_a_restore_s_keyboard_entry_is_always_drawn() {
    let mut fx = Fx::new(restore_of(untracked(40)), fake, 80, 25);
    let l = fx.boxed("Fake restore");
    let first = place(&l, "[X] dir/file00.txt");
    fx.focus(choice_id(dialogs::row_id(0), 0));
    fx.drv
        .wheel(&mut fx.host, at_cell(first.x + 4, first.y + 1), -1.0);
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(3), 0)));
    fx.frame(space());
    let mut want = vec![true; 40];
    want[3] = false;
    assert_eq!(chosen(&fx), want, "the drawn one, not the first");
    let l = fx.boxed("Fake restore");
    let three = place(&l, "[ ] dir/file03.txt");
    assert_eq!(pen_at(&l, three.x, three.y), bar_pen());

    fx.focus(dialogs::run_id());
    fx.drv.key(&mut fx.host, Key::Tab, Modifiers::SHIFT);
    fx.idle(1);
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(39), 0)));
    let l = fx.boxed("Fake restore");
    let last = place(&l, "[X] dir/file39.txt");
    assert_eq!(pen_at(&l, last.x, last.y), bar_pen(), "{:#?}", rows(&l));
}

/// A terminal for [`x4d_a_scrolled_restore_is_the_same_cells_in_the_terminal`]: `size`, and one
/// burst of events each time the backend has asked three times since the last (its pass done and
/// printed); then the run ends.
struct Script {
    size: (u16, u16),
    bursts: std::collections::VecDeque<Vec<crossterm::event::Event>>,
    now: std::collections::VecDeque<crossterm::event::Event>,
    asked: usize,
}

impl term::Tty for Script {
    fn raw(&mut self, _on: bool) -> std::io::Result<()> {
        Ok(())
    }
    fn size(&mut self) -> std::io::Result<(u16, u16)> {
        Ok(self.size)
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

/// `d` in `term::Backend` on an 80×25 terminal sent `bursts` ([`Script`]): its last screen as
/// `SOPEN_CELLS` writes it, and the dialog's draft then.
fn in_terminal(d: ActionDialog, bursts: Vec<Vec<crossterm::event::Event>>) -> (String, Action) {
    let tty = Script {
        size: (80, 25),
        bursts: bursts.into(),
        now: Default::default(),
        asked: 0,
    };
    let ctx = egui::Context::default();
    chrome::install(&ctx);
    let mut b = term::Backend::new(tty, std::io::sink(), ctx, true);
    let ends = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut tui = InTerminal {
        host: Host {
            dialog: Some(d),
            planner: fake,
            ends: Vec::new(),
            covers: Vec::new(),
        },
        ends,
    };
    let mut no_switch =
        |_: &mut term::Backend<Script, std::io::Sink>| panic!("no switch in this test");
    let end = b.run(&mut tui, &mut no_switch).expect("the run");
    assert_eq!(end, term::End::Signal(libc::SIGTERM));
    let draft = (tui.host.dialog.as_ref())
        .unwrap_or_else(|| panic!("still open: {:?}", tui.host.ends))
        .draft()
        .clone();
    (term::cells_text(&b.screen(), None), draft)
}

fn press(code: crossterm::event::KeyCode) -> crossterm::event::Event {
    use crossterm::event::{Event as CEvent, KeyEvent, KeyModifiers};
    CEvent::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// The terminal printed twice, then Tab to the first entry.
fn tab_in() -> Vec<Vec<crossterm::event::Event>> {
    use crossterm::event::{Event as CEvent, KeyCode};
    vec![
        vec![CEvent::FocusGained],
        vec![CEvent::FocusGained],
        vec![press(KeyCode::Tab)],
    ]
}

/// The scrolled restore in `term::Backend` is the window's cells: 40 entries on 80×25, Tab to the
/// first, ↓ twenty times and Space — the same keys in both, each printed — give the same grid,
/// character and colours, with the entries scrolled to the twenty-first and it turned off.
#[test]
fn x4d_a_scrolled_restore_is_the_same_cells_in_the_terminal() {
    use crossterm::event::KeyCode;
    let mut bursts = tab_in();
    bursts.extend((0..20).map(|_| vec![press(KeyCode::Down)]));
    bursts.push(vec![press(KeyCode::Char(' '))]);
    let (in_terminal, _) = in_terminal(restore_of(untracked(40)), bursts);

    let mut fx = Fx::new(restore_of(untracked(40)), fake, 80, 25);
    fx.press(Key::Tab);
    for _ in 0..20 {
        fx.press(Key::ArrowDown);
    }
    fx.frame(space());
    let layers = cells::layers(&fx.drv.ctx);
    let in_window = term::cells_text(&term::compose(&fx.drv.ctx, &layers, 80, 25), None);
    assert_eq!(in_terminal, in_window);
    assert!(
        in_window.contains("[ ] dir/file20.txt → ffffffff"),
        "{in_window}"
    );
    assert!(!in_window.contains("dir/file00.txt"), "{in_window}");
    assert!(!in_window.contains(dialogs::TOO_SHORT), "{in_window}");
}

/// The terminal prints no pass while input waits: ↓ ten times and Space sent back to back move
/// the keyboard to the eleventh entry, which the printed screen never showed, so that Space turns
/// nothing; the screen then shows it, and a Space after that turns it off.
#[test]
fn x4d_a_space_the_terminal_never_showed_turns_no_entry() {
    use crossterm::event::KeyCode;
    let mut bursts = tab_in();
    let mut keys: Vec<_> = (0..10).map(|_| press(KeyCode::Down)).collect();
    keys.push(press(KeyCode::Char(' ')));
    bursts.push(keys);
    let (screen, draft) = in_terminal(restore_of(untracked(40)), bursts.clone());
    let Action::Restore { entries, .. } = draft else {
        panic!("{draft:?}");
    };
    assert_eq!(entries.iter().filter(|e| !e.chosen).count(), 0, "{screen}");
    assert!(screen.contains("[X] dir/file10.txt → ffffffff"), "{screen}");

    bursts.push(vec![press(KeyCode::Char(' '))]);
    let (screen, draft) = in_terminal(restore_of(untracked(40)), bursts);
    let Action::Restore { entries, .. } = draft else {
        panic!("{draft:?}");
    };
    let off: Vec<usize> = (0..40).filter(|&k| !entries[k].chosen).collect();
    assert_eq!(off, [10], "{screen}");
    assert!(screen.contains("[ ] dir/file10.txt → ffffffff"), "{screen}");
}

/// ↓ in passes back to back — a terminal's keys, no pass between them — moves the keyboard one
/// entry a press: egui's own move by the arrow, which its lock on the arrows lets through in a
/// choice's first pass with the keyboard, never adds a second.
#[test]
fn x4d_arrows_back_to_back_move_one_entry_each() {
    use crossterm::event::KeyCode;
    let mut bursts = tab_in();
    let mut keys: Vec<_> = (0..12).map(|_| press(KeyCode::Down)).collect();
    keys.push(press(KeyCode::Char(' ')));
    bursts.push(keys);
    bursts.push(vec![press(KeyCode::Char(' '))]);
    let (screen, draft) = in_terminal(restore_of(untracked(40)), bursts);
    let Action::Restore { entries, .. } = draft else {
        panic!("{draft:?}");
    };
    let off: Vec<usize> = (0..40).filter(|&k| !entries[k].chosen).collect();
    assert_eq!(off, [12], "{screen}");
}

/// Fix-check (both): Tab and Shift+Tab in a burst the terminal never printed go to the entry
/// after or before the one with the keyboard, however far it is from what the screen showed:
/// ↓ twenty times and Tab, then Space, turn the twenty-second entry; ↓ twenty times and
/// Shift+Tab, the twentieth.
#[test]
fn x4d_tab_in_an_unprinted_burst_goes_to_the_next_entry() {
    use crossterm::event::{Event as CEvent, KeyCode, KeyEvent, KeyModifiers};
    let back = CEvent::Key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
    for (tab, want) in [(press(KeyCode::Tab), 21), (back, 19)] {
        let mut bursts = tab_in();
        let mut keys: Vec<_> = (0..20).map(|_| press(KeyCode::Down)).collect();
        keys.push(tab.clone());
        bursts.push(keys);
        bursts.push(vec![press(KeyCode::Char(' '))]);
        let (screen, draft) = in_terminal(restore_of(untracked(40)), bursts);
        let Action::Restore { entries, .. } = draft else {
            panic!("{draft:?}");
        };
        let off: Vec<usize> = (0..40).filter(|&k| !entries[k].chosen).collect();
        assert_eq!(off, [want], "{tab:?}\n{screen}");
    }
}

/// Review L-e: a pass that changes nothing builds the form's controls no more, and finds each
/// choice's state without walking the others': a restore of 5,000 entries scrolled to its end.
#[test]
fn x4d_an_idle_restore_pass_builds_and_walks_nothing_of_its_entries() {
    use crate::gui::browser::ops::dialog::work;
    let mut fx = Fx::new(restore_of(untracked(5_000)), fake, 80, 25);
    let first = place(&fx.boxed("Fake restore"), "[X] dir/file00.txt");
    fx.drv
        .wheel(&mut fx.host, at_cell(first.x + 4, first.y), -10_000.0);
    dialogs::built();
    work::take();
    fx.idle(10);
    assert_eq!(dialogs::built(), 0, "the form's controls built again");
    let done = work::take();
    assert!(done.looked <= 10 * (5_000 + 100), "{done:?}");
}

/// An entry's notes come with it: ↓ onto an entry that moved since, at the rows' foot, shows its
/// `moved since (now …)` under it, so its second, explicit choice is made with it on screen, and
/// the last entry's shows too; ↓ from an occupied path's `[ ] replace` goes to the entry under it,
/// ↑ back to the path's own choice.
#[test]
fn x4d_a_scrolled_restore_shows_an_entry_with_its_notes() {
    let mut all = untracked(30);
    for k in [9, 29] {
        all[k].subject = Subject::Ref(format!("refs/heads/b{k:02}"));
        all[k].how = RestoreHow::Ref;
        all[k].now = Value::Object(oid('c'));
        all[k].moved_since = true;
    }
    all[15].now = Value::Occupied;
    let mut fx = Fx::new(restore_of(all), fake, 80, 25);
    let note = "    moved since (now cccccccc)";
    fx.focus(choice_id(dialogs::row_id(0), 0));
    for _ in 0..9 {
        fx.press(Key::ArrowDown);
    }
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(9), 0)));
    let l = fx.boxed("Fake restore");
    let nine = place(&l, "[ ] refs/heads/b09 → ffffffff");
    assert_eq!(place(&l, note).y, nine.y + 1, "{:#?}", rows(&l));
    fx.frame(space());
    assert!(chosen(&fx)[9], "its second, explicit choice");

    fx.focus(choice_id(dialogs::row_id(15), 1));
    let l = fx.boxed("Fake restore");
    let fifteen = place(&l, "[X] dir/file15.txt → ffffffff  [ ] replace");
    let rule = place(&l, "    occupied: left as it is unless replace is chosen");
    assert_eq!(rule.y, fifteen.y + 1, "{:#?}", rows(&l));
    fx.press(Key::ArrowDown);
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(16), 0)));
    fx.press(Key::ArrowUp);
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(15), 0)));

    for _ in 0..14 {
        fx.press(Key::ArrowDown);
    }
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(29), 0)));
    let l = fx.boxed("Fake restore");
    let last = place(&l, "[ ] refs/heads/b29 → ffffffff");
    assert_eq!(place(&l, note).y, last.y + 1, "{:#?}", rows(&l));
    stands_whole(&fx, &l);
    same_in_a_terminal(&fx.drv);
}

/// A restore of 5,000 entries keeps its box: ten passes that change nothing lay out nothing —
/// neither the host's `covers` nor the pass — and a Space that turns an entry off lays it out
/// once more.
#[test]
fn x4d_a_restore_keeps_its_box_while_nothing_changes() {
    use crate::gui::browser::ops::dialog::work;
    let mut fx = Fx::new(restore_of(untracked(5_000)), fake, 80, 25);
    fx.focus(choice_id(dialogs::row_id(0), 0));
    work::take();
    fx.idle(10);
    assert_eq!(work::take().laid, 0, "ten passes that change nothing");
    fx.frame(space());
    assert_eq!(work::take().laid, 1, "a Space, once");
    assert!(!chosen(&fx)[0], "turned off");
    fx.idle(10);
    assert_eq!(work::take().laid, 0, "and nothing after");
}

/// Review round 1 (F1), in a restore: a click in the pass right after the wheel moved the
/// entries turns the entry the screen shows under the pointer, and no other.
#[test]
fn x4d_a_click_right_after_the_wheel_turns_the_entry_under_it() {
    let mut fx = Fx::new(restore_of(untracked(40)), fake, 80, 25);
    let first = place(&fx.boxed("Fake restore"), "[X] dir/file00.txt");
    fx.drv.move_to(&mut fx.host, at_cell(first.x + 4, first.y));
    let notch = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, -1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    fx.raw(vec![notch]);
    let l = fx.boxed("Fake restore");
    let under = (0..40)
        .find(|k| place_or(&l, &format!("[X] dir/file{k:02}.txt")).is_some_and(|c| c.y == first.y))
        .unwrap_or_else(|| panic!("{:#?}", rows(&l)));
    assert_ne!(under, 0, "the entries moved");
    fx.drv.press(&mut fx.host, egui::PointerButton::Primary);
    fx.drv.release(&mut fx.host, egui::PointerButton::Primary);
    fx.idle(1);
    let mut want = vec![true; 40];
    want[under] = false;
    assert_eq!(chosen(&fx), want);
}

/// Where `text` first stands in the layer, if it does.
fn place_or(l: &Arc<Layer>, text: &str) -> Option<Cells> {
    cells::find(std::slice::from_ref(l), text)
        .first()
        .map(|hit| hit.cells)
}

/// Review round 1 (GPT): keys that come with a resize, before the taller box has been painted,
/// turn no entry: Tab from the last entry shown and Space in the pass the grid grows give the
/// keyboard to the next entry and turn nothing; once the screen shows the box, Space turns it.
#[test]
fn x4d_keys_with_a_resize_turn_no_entry_the_screen_has_not_shown() {
    let mut fx = Fx::new(restore_of(untracked(40)), fake, 80, 25);
    let l = fx.boxed("Fake restore");
    let last = (0..40)
        .rev()
        .find(|k| place_or(&l, &format!("[X] dir/file{k:02}.txt")).is_some())
        .expect("some shown");
    fx.focus(choice_id(dialogs::row_id(last), 0));
    fx.drv.resize(80.0 * CELL.x, 30.0 * CELL.y);
    let mut events = vec![down(Key::Tab)];
    events.extend(space());
    fx.frame(events);
    assert_eq!(fx.focused(), Some(choice_id(dialogs::row_id(last + 1), 0)));
    assert_eq!(chosen(&fx), vec![true; 40], "nothing turned");
    fx.frame(space());
    let mut want = vec![true; 40];
    want[last + 1] = false;
    assert_eq!(chosen(&fx), want);
}

/// Review round 1 (L3): a restore opened in the pass after another closed starts at its top, not
/// where the other's entries were scrolled to.
#[test]
fn x4d_a_restore_opened_after_another_starts_at_its_top() {
    let mut fx = Fx::new(restore_of(untracked(40)), fake, 80, 25);
    let first = place(&fx.boxed("Fake restore"), "[X] dir/file00.txt");
    fx.drv
        .wheel(&mut fx.host, at_cell(first.x + 4, first.y), -5.0);
    let l = fx.boxed("Fake restore");
    assert!(place_or(&l, "dir/file00.txt").is_none(), "{:#?}", rows(&l));
    fx.host.dialog = Some(restore_of(untracked(40)));
    fx.idle(2);
    let l = fx.boxed("Fake restore");
    assert_eq!(
        place_or(&l, "[X] dir/file00.txt").map(|c| c.y),
        Some(first.y),
        "{:#?}",
        rows(&l)
    );
}

/// Entries that fit draw as they did before they could scroll: a restore whose box stands whole
/// only with its shadow's row cut (14 entries on 80×25) and one a row shorter keep every entry
/// on a row of its own, the box's border beside them, and the same rows as before F-restore-scroll
/// (taken on 36a1058).
#[test]
fn x4d_a_restore_that_fits_draws_as_before() {
    for (n, before) in [(14, FITS_14), (13, FITS_13)] {
        let fx = Fx::new(restore_of(untracked(n)), fake, 80, 25);
        let l = fx.boxed("Fake restore");
        let all = rows(&l);
        assert_eq!(all, before, "{n} entries");
        let border = fx.host.covers[0].right() - 1;
        for k in 0..n {
            let at = place(&l, &format!("[X] dir/file{k:02}.txt"));
            assert_eq!(
                symbol_at(&l, border, at.y),
                "║",
                "{n}: no scroll bar at {k}"
            );
        }
        assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "{n}: Run is on");
        same_in_a_terminal(&fx.drv);
    }
}

/// [`x4d_a_restore_that_fits_draws_as_before`]'s rows, as 36a1058 drew them.
const FITS_14: &[&str] = &[
    "╔══════════════════════════════ Fake restore ══════════════════════════════╗  ",
    "║                                                                          ║  ",
    "║ restore loses this                                                       ║  ",
    "║                                                                          ║  ",
    "║ [X] dir/file00.txt → ffffffff                                            ║  ",
    "║ [X] dir/file01.txt → ffffffff                                            ║  ",
    "║ [X] dir/file02.txt → ffffffff                                            ║  ",
    "║ [X] dir/file03.txt → ffffffff                                            ║  ",
    "║ [X] dir/file04.txt → ffffffff                                            ║  ",
    "║ [X] dir/file05.txt → ffffffff                                            ║  ",
    "║ [X] dir/file06.txt → ffffffff                                            ║  ",
    "║ [X] dir/file07.txt → ffffffff                                            ║  ",
    "║ [X] dir/file08.txt → ffffffff                                            ║  ",
    "║ [X] dir/file09.txt → ffffffff                                            ║  ",
    "║ [X] dir/file10.txt → ffffffff                                            ║  ",
    "║ [X] dir/file11.txt → ffffffff                                            ║  ",
    "║ [X] dir/file12.txt → ffffffff                                            ║  ",
    "║ [X] dir/file13.txt → ffffffff                                            ║  ",
    "║                                                                          ║  ",
    "║ Changes                                                                     ",
    "║                                                                          ║  ",
    "║ [ Run ]  [ Cancel ]                                                      ║  ",
    "║ Enter runs · Esc cancels                                                 ║  ",
    "║                                                                          ║  ",
    "╚══════════════════════════════════════════════════════════════════════════╝  ",
];
const FITS_13: &[&str] = &[
    "╔══════════════════════════════ Fake restore ══════════════════════════════╗  ",
    "║                                                                          ║  ",
    "║ restore loses this                                                       ║  ",
    "║                                                                          ║  ",
    "║ [X] dir/file00.txt → ffffffff                                            ║  ",
    "║ [X] dir/file01.txt → ffffffff                                            ║  ",
    "║ [X] dir/file02.txt → ffffffff                                            ║  ",
    "║ [X] dir/file03.txt → ffffffff                                            ║  ",
    "║ [X] dir/file04.txt → ffffffff                                            ║  ",
    "║ [X] dir/file05.txt → ffffffff                                            ║  ",
    "║ [X] dir/file06.txt → ffffffff                                            ║  ",
    "║ [X] dir/file07.txt → ffffffff                                            ║  ",
    "║ [X] dir/file08.txt → ffffffff                                            ║  ",
    "║ [X] dir/file09.txt → ffffffff                                            ║  ",
    "║ [X] dir/file10.txt → ffffffff                                            ║  ",
    "║ [X] dir/file11.txt → ffffffff                                            ║  ",
    "║ [X] dir/file12.txt → ffffffff                                            ║  ",
    "║                                                                          ║  ",
    "║ Changes                                                                     ",
    "║                                                                          ║  ",
    "║ [ Run ]  [ Cancel ]                                                      ║  ",
    "║ Enter runs · Esc cancels                                                 ║  ",
    "║                                                                          ║  ",
    "╚══════════════════════════════════════════════════════════════════════════╝  ",
    "                                                                              ",
];

/// F-kit-tab in an action's dialog: `[Tab, Space]` from a field types the blank there and presses
/// nothing the Tab reaches (the field read the whole pass); `[Space, Tab]` on a focused `[ Run ]`
/// presses Run once and never Cancel, which the Tab gave the keyboard to.
#[test]
fn x4d_space_in_one_pass_with_a_tab_presses_only_what_had_the_keyboard() {
    let edit = || {
        let prefill = Prefill {
            remotes: vec![Remote {
                name: "origin".into(),
                url: "https://example.com/x.git".into(),
                push_url: None,
            }],
            ..Prefill::default()
        };
        let opened =
            ActionDialog::open(A::EditRemote, &Target::Repository, &dirty(), &prefill, fake);
        Fx::new(dialog(opened), fake, 100, 30)
    };
    let mut fx = edit();
    fx.focus(dialogs::field_id(2));
    let mut events = vec![down(Key::Tab)];
    events.extend(space());
    fx.frame(events);
    assert!(
        fx.host.ends.is_empty(),
        "Run not pressed: {:?}",
        fx.host.ends
    );
    assert_eq!(
        fx.focused(),
        Some(dialogs::run_id()),
        "the Tab moved on to Run"
    );

    let mut fx = edit();
    fx.focus(dialogs::run_id());
    let mut events = space();
    events.push(down(Key::Tab));
    fx.frame(events);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "Run, once, not Cancel: {:?}",
        fx.host.ends
    );
}

/// Typing, Shift+Enter and Enter in one pass: the message holds the new line, but the screen
/// showed the plan before it, so that Enter runs nothing and the hint says the plan changed; the
/// next Enter runs exactly what was typed.
#[test]
fn x4d_typing_and_enter_in_one_pass_show_the_plan_before_it_runs() {
    let d = open(A::Commit, Target::Uncommitted, &dirty(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    fx.frame(vec![
        Event::Text("가".into()),
        key(Key::Enter, true, Modifiers::SHIFT),
        Event::Text("나".into()),
        down(Key::Enter),
    ]);
    assert!(fx.host.ends.is_empty(), "{:?}", fx.host.ends);
    let l = fx.boxed("Fake commit");
    assert!(
        rows(&l).join("\n").contains(dialogs::CHANGED),
        "{:#?}",
        rows(&l)
    );
    fx.press(Key::Enter);
    assert_eq!(
        fx.host.ends,
        [DialogEnd::Run {
            action: Action::Commit {
                message: "가\n나".into(),
                amend: false,
                no_verify: false
            },
            dont_ask_again: false
        }]
    );
}

/// Space chooses one of several and turns any of several, once a press, and each change plans
/// again: Name and email's "globally", Commit's "Skip hooks" (two presses in one pass: off again).
#[test]
fn x4d_choices_by_the_keyboard_plan_again() {
    let d = open(A::User, Target::Repository, &dirty(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    assert_eq!(
        fx.focused(),
        Some(dialogs::field_id(0)),
        "Name has the typing"
    );
    fx.focus(choice_id(dialogs::row_id(0), 1));
    fx.frame(space());
    let Action::User { scope, .. } = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(scope, ConfigScope::Global);
    assert!(matches!(
        asked().last(),
        Some(Action::User {
            scope: ConfigScope::Global,
            ..
        })
    ));
    let l = fx.boxed("Fake user");
    let all = rows(&l).join("\n");
    assert!(
        all.contains("Where ( ) for this repository  (•) globally"),
        "{all}"
    );

    let d = open(A::Commit, Target::Uncommitted, &dirty(), fake);
    let mut fx = Fx::new(d, fake, 100, 30);
    fx.focus(choice_id(dialogs::row_id(0), 1));
    let mut twice = space();
    twice.extend(space());
    fx.frame(twice);
    assert!(
        matches!(
            fx.draft(),
            Action::Commit {
                no_verify: false,
                amend: false,
                ..
            }
        ),
        "{:?}",
        fx.draft()
    );
    fx.frame(space());
    assert!(
        matches!(
            fx.draft(),
            Action::Commit {
                no_verify: true,
                ..
            }
        ),
        "{:?}",
        fx.draft()
    );
}

/// Amend's "edit it" brings its message field, which takes the keyboard as it shows; "keep its
/// message" keeps what was typed for when it is chosen again.
#[test]
fn x4d_amend_s_message_takes_the_keyboard_when_it_shows() {
    let prefill = Prefill {
        message: Some("old".into()),
        ..Prefill::default()
    };
    let opened = ActionDialog::open(A::Amend, &Target::Uncommitted, &dirty(), &prefill, fake);
    let mut fx = Fx::new(dialog(opened), fake, 100, 30);
    assert_eq!(fx.draft(), Action::Amend { message: None });
    fx.click("( ) edit it");
    fx.idle(1);
    assert_eq!(
        fx.draft(),
        Action::Amend {
            message: Some("old".into())
        }
    );
    assert_eq!(
        fx.focused(),
        Some(dialogs::field_id(0)),
        "the message has it"
    );
    fx.frame(vec![Event::Text("new ".into())]);
    assert_eq!(
        fx.draft(),
        Action::Amend {
            message: Some("new old".into())
        },
        "typed at its start, as a message opens"
    );
    fx.click_in("Fake amend", "( ) keep its message");
    assert_eq!(fx.draft(), Action::Amend { message: None });
    fx.click("( ) edit it");
    assert_eq!(
        fx.draft(),
        Action::Amend {
            message: Some("new old".into())
        }
    );
}

// ---------------------------------------------------------------------------------------------
// The restore (03 §8.3).

fn entries(stamp: &str) -> Vec<RestoreEntry> {
    let backup_ref = |kind: BackupKind, name: &str, at: char| BackupRef {
        kind,
        refname: format!("refs/sopen-backup/{stamp}/{name}"),
        oid: oid(at),
        subject: "first".into(),
    };
    vec![
        RestoreEntry {
            subject: Subject::Ref("refs/heads/기능".into()),
            how: RestoreHow::CheckedOut,
            backup: Some(backup_ref(
                BackupKind::Head("기능".into()),
                "heads/기능",
                'a',
            )),
            before: Value::Object(oid('a')),
            now: Value::Object(oid('b')),
            moved_since: false,
            chosen: false,
            replace: false,
        },
        RestoreEntry {
            subject: Subject::Ref("refs/heads/feature".into()),
            how: RestoreHow::Ref,
            backup: Some(backup_ref(
                BackupKind::Head("feature".into()),
                "heads/feature",
                'b',
            )),
            before: Value::Object(oid('b')),
            now: Value::Object(oid('c')),
            moved_since: true,
            chosen: false,
            replace: false,
        },
        RestoreEntry {
            subject: Subject::Path("build/out.txt".into()),
            how: RestoreHow::Files,
            backup: Some(backup_ref(BackupKind::Files, "files", 'e')),
            before: Value::Object(oid('f')),
            now: Value::Occupied,
            moved_since: false,
            chosen: false,
            replace: false,
        },
    ]
}

/// A restore's dialog in cells: each entry a row of its own, chosen unless it moved since, its
/// `moved since (now …)` under it; the occupied path's `[ ] replace` beside it and its rule under
/// it. A click on `[ ] replace` and Space on an entry plan again; the same cells in a terminal.
#[test]
fn x4d_a_restore_lists_its_entries_in_cells() {
    let stamp = "20261128T101500Z";
    let d = dialog(ActionDialog::restore(
        stamp.into(),
        entries(stamp),
        None,
        &repo(),
        fake,
    ));
    let mut fx = Fx::new(d, fake, 100, 30);
    let l = fx.boxed("Fake restore");
    let all = rows(&l).join("\n");
    for text in [
        "[X] refs/heads/기능 → aaaaaaaa",
        "[ ] refs/heads/feature → bbbbbbbb",
        "    moved since (now cccccccc)",
        "[X] build/out.txt → ffffffff  [ ] replace",
        "    occupied: left as it is unless replace is chosen",
    ] {
        assert!(all.contains(text), "{text:?} not in the dialog:\n{all}");
    }
    let moved = place(&l, "moved since").y;
    assert_eq!(moved, place(&l, "refs/heads/feature").y + 1, "under it");
    same_in_a_terminal(&fx.drv);
    fx.click("[ ] replace");
    let Some(Action::Restore {
        entries: planned, ..
    }) = asked().last().cloned()
    else {
        panic!("{:?}", asked());
    };
    assert!(planned[2].replace, "replace chosen for the occupied path");
    // Space on the entry that moved: its second, explicit choice.
    fx.focus(choice_id(dialogs::row_id(1), 0));
    fx.frame(space());
    let Action::Restore { entries: now, .. } = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(
        now.iter().map(|e| e.chosen).collect::<Vec<_>>(),
        [true, true, true]
    );
    fx.press(Key::Enter);
    assert!(matches!(
        &fx.host.ends[..],
        [DialogEnd::Run {
            action: Action::Restore { .. },
            ..
        }]
    ));

    // What runs is what the entries say: Space on the first entry turns it off; nothing replaces.
    let d = dialog(ActionDialog::restore(
        stamp.into(),
        entries(stamp),
        None,
        &repo(),
        fake,
    ));
    let mut fx = Fx::new(d, fake, 100, 30);
    fx.focus(choice_id(dialogs::row_id(0), 0));
    fx.frame(space());
    fx.press(Key::Enter);
    match &fx.host.ends[..] {
        [DialogEnd::Run {
            action: Action::Restore { entries, .. },
            ..
        }] => {
            assert!(!entries[0].chosen, "turned off");
            assert!(entries[2].chosen && !entries[2].replace, "left as it is");
        }
        other => panic!("{other:?}"),
    }
}

/// In an ambiguous-wide terminal a restore entry's `→`, sopen's own between a name and a value,
/// is §10's `>`, written at the source (T38); the plan's lines, the planner's text with names in
/// it, and the hint's `·` stay as written. The box is the same cells either way.
#[test]
fn x4d_an_ambiguous_wide_terminal_reads_a_restore_entry_s_arrow_as_a_stand_in() {
    let stamp = "20261128T101500Z";
    let d = || {
        dialog(ActionDialog::restore(
            stamp.into(),
            entries(stamp),
            None,
            &repo(),
            fake,
        ))
    };
    let fx = Fx::new(d(), fake, 100, 30);
    let narrow = fx.host.covers.clone();
    let mut drv = Driver::new(800.0, 480.0);
    cells::set_ambiguous_wide(&drv.ctx, true);
    let mut host = Host {
        dialog: Some(d()),
        planner: fake,
        ends: Vec::new(),
        covers: Vec::new(),
    };
    drv.idle(&mut host, 2);
    let l = boxed(&drv, "Fake restore").expect("in cells");
    let all = rows(&l).join("\n");
    assert!(all.contains("[X] refs/heads/기능 > aaaaaaaa"), "{all}");
    assert!(
        all.contains("[X] build/out.txt > ffffffff  [ ] replace"),
        "{all}"
    );
    assert!(all.contains("  restore: 11111111 → 22222222"), "{all}");
    assert!(all.contains("Enter runs · Esc cancels"), "{all}");
    // What it said it covers is where it stood: the box and its shadow, as in a narrow terminal.
    let stood = narrow[0].union(narrow[1]).union(narrow[2]);
    assert_eq!(l.buf.area, stood, "the same box");
    assert_eq!(host.covers, narrow);
    same_in_a_terminal(&drv);
}

/// The pointer: a click on `[ Run ]` runs, on `[ Cancel ]` cancels, outside the box cancels.
#[test]
fn x4d_clicks_on_the_buttons_and_outside_the_box() {
    let stash = Target::Stash(stash_row());
    let d = || open(A::StashDrop, stash.clone(), &repo(), fake);
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.click("[ Run ]");
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
    let mut fx = Fx::new(d(), fake, 100, 30);
    fx.click("[ Cancel ]");
    assert_eq!(fx.host.ends, [DialogEnd::Cancel]);
    let mut fx = Fx::new(d(), fake, 100, 30);
    let frame = fx.host.covers[0];
    assert!(frame.x > 2, "room left of the box: {frame:?}");
    fx.drv.click(&mut fx.host, at_cell(1, frame.y + 2));
    fx.idle(1);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel], "a click outside it");
}

// ---------------------------------------------------------------------------------------------
// The plan that scrolls.

/// The plan's rows stand up to three fifths of the grid and then scroll — the wheel over the box
/// and the box's scroll bar on its right border — and give way first on a short grid; a line
/// longer than a row wraps two cells in.
#[test]
fn x4d_the_plan_scrolls_past_three_fifths_of_the_grid() {
    let stash = Target::Stash(stash_row());
    let d = open(A::StashDrop, stash.clone(), &repo(), long);
    let mut fx = Fx::new(d, long, 100, 40);
    let l = fx.boxed("Long stash-drop");
    let all = rows(&l);
    let (runs, top) = (place(&l, "Runs").y, l.buf.area.y);
    let row = |y: u16| all[usize::from(y - top)].clone();
    assert!(row(runs + 1).contains("git first word"), "{all:#?}");
    // The long line goes on two cells in (the box 76 cells inside: 74 a row).
    assert!(
        row(runs + 2).starts_with("║   word"),
        "the long line's second row: {:?}",
        row(runs + 2)
    );
    // 24 rows (40 × 3 / 5): the heading, the long line's three, 20 steps (02 to 21).
    assert!(row(runs + 23).contains("git step 21"), "{all:#?}");
    assert!(!row(runs + 24).contains("git step"), "{all:#?}");
    let frame = fx.host.covers[0];
    let border = frame.right() - 1;
    let seen = l.seen();
    let at = |y: u16| {
        let row = &seen[usize::from(y - top)];
        row[usize::from(border - l.buf.area.x)].symbol.clone()
    };
    assert_eq!(at(runs), "↑", "the scroll bar on the border");
    assert_eq!(at(runs + 23), "↓");
    // The wheel over the box scrolls the rows.
    let middle = at_cell(frame.x + 10, runs + 5);
    fx.drv.wheel(&mut fx.host, middle, -1.0);
    let l = fx.boxed("Long stash-drop");
    assert!(
        !rows(&l).join("\n").contains("git first"),
        "scrolled: {:#?}",
        rows(&l)
    );
    same_in_a_terminal(&fx.drv);

    // A short grid: the plan gives way; the buttons and the hint stay inside it.
    let d = open(A::StashDrop, stash, &repo(), long);
    let fx = Fx::new(d, long, 100, 16);
    let l = fx.boxed("Long stash-drop");
    assert!(fx.host.covers[0].bottom() < 16, "{:?}", fx.host.covers);
    let all = rows(&l).join("\n");
    assert!(
        all.contains("[ Run ]") && all.contains("Enter runs"),
        "{all}"
    );
    same_in_a_terminal(&fx.drv);
}

// ---------------------------------------------------------------------------------------------
// Every form and every dialog without options.

/// 03 §7.6–§7.7's forms and every dialog without options are cells: each its box titled with its
/// plan, its options, the same cells in a terminal.
#[test]
fn x4d_every_form_here_and_every_dialog_without_options_is_cells() {
    let d = dirty();
    let mut conflicted = dirty();
    conflicted.status.entries.push(conflict("c.txt"));
    let remote = Target::Label(remote_label("origin/feature"));
    let remotes = "Remote (•) origin  ( ) 백업";
    let confirm = |action: Action| dialog(ActionDialog::confirm(action, &d, fake));
    let cases: Vec<(ActionDialog, &str)> = vec![
        (
            open(A::Commit, Target::Uncommitted, &d, fake),
            "[ ] Skip hooks",
        ),
        (
            open(A::Amend, Target::Uncommitted, &d, fake),
            "Message (•) keep its message  ( ) edit it",
        ),
        (
            open(A::Stash, Target::Uncommitted, &d, fake),
            "[ ] Include untracked files",
        ),
        (
            open(A::ResetChanges, Target::Uncommitted, &d, fake),
            "(•) mixed (unstage all)",
        ),
        (
            open(A::Clean, Target::Uncommitted, &d, fake),
            "[X] Folders too (-d)",
        ),
        (
            open(A::Fetch, Target::Repository, &d, fake),
            "[ ] Prune  [ ] Prune tags",
        ),
        (open(A::FetchRemote, Target::Repository, &d, fake), remotes),
        (open(A::PruneRemote, Target::Repository, &d, fake), remotes),
        (open(A::DeleteRemote, Target::Repository, &d, fake), remotes),
        (
            open(A::AddRemote, Target::Repository, &d, fake),
            "[X] Fetch now",
        ),
        (
            open(A::EditRemote, Target::Repository, &d, fake),
            "Push URL (blank: the fetch URL)",
        ),
        (
            open(A::User, Target::Repository, &d, fake),
            "(•) for this repository",
        ),
        (
            open(A::UserRemove, Target::Repository, &d, fake),
            "(•) this repository",
        ),
        (
            open(
                A::Discard,
                Target::Files(vec![changed("문서.txt")]),
                &d,
                fake,
            ),
            "git discard",
        ),
        (
            open(
                A::Ours,
                Target::Files(vec![conflict("c.txt")]),
                &conflicted,
                fake,
            ),
            "git ours",
        ),
        (
            open(A::StashDrop, Target::Stash(stash_row()), &d, fake),
            "git stash-drop",
        ),
        (
            open(A::DeleteRemoteBranch, remote, &d, fake),
            "git delete-remote-branch",
        ),
        (
            open(A::CheckoutBranch, Target::Label(local("feature")), &d, fake),
            "git checkout-branch",
        ),
        (open(A::Stage, Target::Uncommitted, &d, fake), "git stage"),
        (
            confirm(Action::DeleteBackup {
                stamp: "20261128T101500Z".into(),
            }),
            "Deleting a backup is the one removal sopen does without a backup.",
        ),
        (confirm(Action::Proceed(Proceed::Continue)), "git continue"),
        (
            confirm(Action::Fetch {
                prune: false,
                prune_tags: false,
            }),
            "git fetch",
        ),
    ];
    for (dialog, shows) in cases {
        let id = dialog.draft().id().as_str().to_string();
        let fx = Fx::new(dialog, fake, 100, 30);
        let title = format!("Fake {id}");
        let l = boxed(&fx.drv, &title).unwrap_or_else(|| panic!("{id}: not in cells"));
        let all = rows(&l).join("\n");
        assert!(all.contains(shows), "{id}: {shows:?} not in\n{all}");
        assert!(!fx.host.covers.is_empty(), "{id}");
        same_in_a_terminal(&fx.drv);
    }
}

/// Edit a remote's fields each hold their own; the Hangul remote's choice loads its URLs; a typed
/// URL reaches the action, a field left alone writes nothing.
#[test]
fn x4d_edit_a_remote_s_fields_and_its_remote() {
    let prefill = Prefill {
        remotes: vec![
            Remote {
                name: "origin".into(),
                url: "https://example.com/x.git".into(),
                push_url: None,
            },
            Remote {
                name: "백업".into(),
                url: "/srv/백업.git".into(),
                push_url: Some("/srv/push.git".into()),
            },
        ],
        ..Prefill::default()
    };
    let opened = ActionDialog::open(A::EditRemote, &Target::Repository, &dirty(), &prefill, fake);
    let mut fx = Fx::new(dialog(opened), fake, 100, 30);
    fx.click("( ) 백업");
    let Action::EditRemote { was, now } = fx.draft() else {
        panic!("{:?}", fx.draft());
    };
    assert_eq!(
        (was.name.as_str(), now.url.as_str()),
        ("백업", "/srv/백업.git")
    );
    fx.idle(1);
    let l = fx.boxed("Fake edit-remote");
    assert_eq!(
        pen_of(&l, "/srv/백업.git"),
        field_pen(),
        "its URL in the field"
    );
    fx.focus(dialogs::field_id(1));
    fx.drv.key(&mut fx.host, Key::A, testkit::command(false));
    fx.frame(vec![Event::Text("/srv/새.git".into())]);
    fx.press(Key::Enter);
    match &fx.host.ends[..] {
        [DialogEnd::Run {
            action: Action::EditRemote { was, now },
            ..
        }] => {
            assert_eq!(now.url, "/srv/새.git");
            assert_eq!(now.push_url, was.push_url, "the push URL left alone");
            assert_eq!(now.name, "백업");
        }
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// In the panel.

/// The git panel blanks the cells its open dialog covers (`GitView::covered`, X4-graph's seam),
/// and the dialog stands over them in cells.
#[test]
fn x4d_the_panel_blanks_under_its_dialog() {
    let mut view = super::tests::fixture_view();
    view.set_repo(dirty());
    let mut fx = super::tests::Fx::new(1000.0, 600.0, view);
    let asked = fx
        .host
        .view
        .open_action(A::Stash, Target::Uncommitted, Prefill::default());
    assert!(asked.is_empty(), "{asked:?}");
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
    let l = boxed(&fx.drv, "Stash the changes").expect("the dialog in cells");
    assert_eq!(l.buf.area.x, covered[0].x);
}

// ---------------------------------------------------------------------------------------------
// F-lost-line: the line of what is lost shows whole, or the dialog does not run.

/// A line of what is lost longer than a narrow grid's row (03 §8.1's two kinds, joined as the
/// planner joins them): three rows at 32 cells inside (a 40-column grid), four at 22 (30).
const LONG_LOST: &str =
    "`feature/long-name` has 12 commits on no other branch; 3 files lose their changes";

/// [`fake`]'s plan, its line of what is lost [`LONG_LOST`].
fn long_lost(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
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

/// Drop of a stash, its line of what is lost [`LONG_LOST`]: a dialog without options.
fn long_drop() -> ActionDialog {
    open(A::StashDrop, Target::Stash(stash_row()), &repo(), long_lost)
}

/// The box shows every word of [`LONG_LOST`], in order and in the text's colour, `[ Run ]` on.
fn shows_it_whole_and_runs(l: &Arc<Layer>) {
    let all = inside(l);
    assert!(all.contains(LONG_LOST), "cut:\n{:#?}", rows(l));
    assert_eq!(pen_of(l, "`feature/long-name`"), text_pen());
    assert_eq!(pen_of(l, "[ Run ]"), text_pen(), "Run is on");
    assert!(!all.contains(dialogs::LOST_UNSHOWN), "{all}");
}

/// F-lost-line: on a short, narrow grid (40×12) a line of what is lost three rows long wraps over
/// all three, every word shown — never cut to `…` while Run is on — and Enter runs; the same cells
/// in a terminal.
#[test]
fn x4d_a_long_lost_line_wraps_whole_and_runs() {
    let mut fx = Fx::new(long_drop(), long_lost, 40, 12);
    let l = fx.boxed("Fake stash-drop");
    shows_it_whole_and_runs(&l);
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// F-lost-line: a grid too small for the whole line of what is lost beside the rest (30×10) never
/// runs: the box says first, whole and in the error colour, that the window is too small to show
/// what is lost; `[ Run ]` is off and Enter runs nothing, Esc still cancels. The same cells in a
/// terminal. Grown to 40×12, the line shows whole, Run is on again and Enter runs.
#[test]
fn x4d_a_grid_too_small_for_the_lost_line_never_runs() {
    let mut fx = Fx::new(long_drop(), long_lost, 30, 10);
    let l = fx.boxed("Fake stash-drop");
    let all = inside(&l);
    assert!(all.contains(dialogs::LOST_UNSHOWN), "{:#?}", rows(&l));
    assert_eq!(pen_of(&l, "the window is too"), error_pen());
    assert!(!all.contains(dialogs::TOO_SHORT), "{all}");
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "Run is off");
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);

    fx.drv.resize(40.0 * CELL.x, 12.0 * CELL.y);
    fx.idle(2);
    let l = fx.boxed("Fake stash-drop");
    shows_it_whole_and_runs(&l);
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );

    let mut fx = Fx::new(long_drop(), long_lost, 30, 10);
    fx.press(Key::Escape);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel]);
}

/// F-lost-line: the line of what is lost takes its rows from a run of choices before it is ever
/// cut. A restore of five entries on 40×14 shows the whole line (three rows), its entries
/// scrolling in one row, and runs; on 40×13, a row short of that, it says the window is too small
/// to show what is lost and does not run — grown back to 40×14, it runs.
#[test]
fn x4d_a_long_lost_line_takes_rows_from_the_entries() {
    let d = || {
        let stamp = "20261128T101500Z";
        dialog(ActionDialog::restore(
            stamp.into(),
            untracked(5),
            None,
            &repo(),
            long_lost,
        ))
    };
    let mut fx = Fx::new(d(), long_lost, 40, 14);
    let l = fx.boxed("Fake restore");
    shows_it_whole_and_runs(&l);
    let all = rows(&l).join("\n");
    assert!(all.contains("[X] dir/file00.txt"), "{all}");
    assert!(
        !all.contains("dir/file04.txt"),
        "its entries scroll:\n{all}"
    );
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );

    let mut fx = Fx::new(d(), long_lost, 40, 13);
    let l = fx.boxed("Fake restore");
    assert!(
        inside(&l).contains(dialogs::LOST_UNSHOWN),
        "{:#?}",
        rows(&l)
    );
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "Run is off");
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    fx.drv.resize(40.0 * CELL.x, 14.0 * CELL.y);
    fx.idle(2);
    shows_it_whole_and_runs(&fx.boxed("Fake restore"));
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// F-lost-line: a grid too small for the box even with its line of what is lost cut (a restore of
/// five entries on 40×11) says that the window is too small to show what is lost — the line it
/// cannot show whole — never cut, in the error colour; Run is off and Enter runs nothing. A one-row
/// line of what is lost says [`dialogs::TOO_SHORT`] instead
/// (`x4d_a_restore_taller_than_the_grid_never_runs`).
#[test]
fn x4d_a_box_too_short_even_with_its_lost_line_cut_says_what_is_lost() {
    let stamp = "20261128T101500Z";
    let d = dialog(ActionDialog::restore(
        stamp.into(),
        untracked(5),
        None,
        &repo(),
        long_lost,
    ));
    let mut fx = Fx::new(d, long_lost, 40, 11);
    let l = fx.boxed("Fake restore");
    let all = inside(&l);
    assert!(all.contains(dialogs::LOST_UNSHOWN), "{:#?}", rows(&l));
    assert!(!all.contains(dialogs::TOO_SHORT), "{all}");
    assert_eq!(pen_of(&l, "the window is too"), error_pen());
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
}

/// F-lost-line: the line that says why Run is off is never cut either. On a narrow grid (40×9)
/// too short for Drop of a stash, whose line of what is lost is one row, the box says
/// [`dialogs::TOO_SHORT`] whole, over two rows, in the error colour; Run is off and Enter runs
/// nothing. The same cells in a terminal.
#[test]
fn x4d_too_short_is_never_cut() {
    let d = open(A::StashDrop, Target::Stash(stash_row()), &repo(), fake);
    let mut fx = Fx::new(d, fake, 40, 9);
    let l = fx.boxed("Fake stash-drop");
    let all = inside(&l);
    assert!(all.contains(dialogs::TOO_SHORT), "cut:\n{:#?}", rows(&l));
    assert!(all.contains("stash-drop loses this"), "{all}");
    assert_eq!(pen_of(&l, "the window is too short"), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), weak_pen(), "Run is off");
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
}

/// [`fake`]'s plan, its line of what is lost naming a Hangul branch: glyphs two cells wide.
fn hangul_lost(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some("`기능` has 3 commits on no other branch".into());
    }
    Ok(p)
}

/// F-lost-line, round 1: on a grid nine columns wide the box's inside is one cell, so a Hangul
/// branch name's glyphs, two cells each, cannot be drawn there though the box stands whole on a
/// tall grid (9×44): it does not run — Enter runs nothing, Esc cancels. Grown to 40×12, it runs.
#[test]
fn x4d_a_lost_glyph_wider_than_the_box_never_runs() {
    let d = || {
        open(
            A::StashDrop,
            Target::Stash(stash_row()),
            &repo(),
            hangul_lost,
        )
    };
    let mut fx = Fx::new(d(), hangul_lost, 9, 44);
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    fx.frame(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    fx.drv.resize(40.0 * CELL.x, 12.0 * CELL.y);
    fx.idle(2);
    let l = fx.boxed("Fake stash-drop");
    assert!(
        inside(&l).contains("`기능` has 3 commits"),
        "{:#?}",
        rows(&l)
    );
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );

    let mut fx = Fx::new(d(), hangul_lost, 9, 44);
    fx.press(Key::Escape);
    assert_eq!(fx.host.ends, [DialogEnd::Cancel]);
}

/// F-lost-line, round 1: a resize and an Enter in the same pass run nothing — the pass's box is
/// not the one the screen showed. Small to big (30×10, Run off, to 40×12, Run on): that Enter runs
/// nothing and the next runs. Big to small (40×12 to 30×10): that Enter runs nothing, nor does the
/// next, Run being off.
#[test]
fn x4d_a_resize_and_enter_in_one_pass_run_nothing() {
    let mut fx = Fx::new(long_drop(), long_lost, 30, 10);
    fx.drv.resize(40.0 * CELL.x, 12.0 * CELL.y);
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "small to big: {:?}", fx.host.ends);
    fx.idle(1);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );

    let mut fx = Fx::new(long_drop(), long_lost, 40, 12);
    fx.drv.resize(30.0 * CELL.x, 10.0 * CELL.y);
    fx.raw(vec![down(Key::Enter)]);
    assert!(fx.host.ends.is_empty(), "big to small: {:?}", fx.host.ends);
    fx.idle(1);
    fx.press(Key::Enter);
    assert!(fx.host.ends.is_empty(), "Run is off: {:?}", fx.host.ends);
}

// ---------------------------------------------------------------------------------------------
// F-wide-cut: in an ambiguous-wide terminal the line of what is lost prints whole, or the dialog
// does not run.

/// A line of what is lost one full row long at 60 columns (52 cells inside), 16 of them Cyrillic
/// letters — one cell each on the grid, two in a terminal that draws a glyph of ambiguous width in
/// two cells.
const CYRILLIC_LOST: &str = "`ветка-исправления` has 2 commits on no other branch";

/// [`fake`]'s plan, its line of what is lost [`CYRILLIC_LOST`].
fn cyrillic_lost(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some(CYRILLIC_LOST.into());
    }
    Ok(p)
}

/// Delete of the branch `ветка-исправления`, its line of what is lost [`CYRILLIC_LOST`].
fn cyrillic_delete() -> ActionDialog {
    let branch = Target::Label(local("ветка-исправления"));
    open(A::DeleteBranch, branch, &repo(), cyrillic_lost)
}

/// The rows of the box `frame` as an ambiguous-wide terminal is sent them: the pass composed for
/// a terminal (`term::compose`) and printed by the real printer (`term::Term`, its `wide` on), a
/// letter it lays in two cells read once — its second cell sends nothing.
pub(super) fn printed_wide(drv: &Driver, frame: Cells) -> Vec<String> {
    let screen = same_in_a_terminal(drv);
    let mut t = term::Term::new(std::io::sink(), true);
    t.wide = true;
    t.draw(&screen).expect("printed");
    let buf = t.shown().expect("printed");
    (frame.top()..frame.bottom())
        .map(|y| {
            (frame.left()..frame.right())
                .map(|x| buf[(x, y)].symbol())
                .collect()
        })
        .collect()
}

/// [`printed_wide`]'s inside, one line, as [`inside`] reads a layer's: a text wrapped over rows
/// reads as it was written.
pub(super) fn printed_inside(drv: &Driver, frame: Cells) -> String {
    (printed_wide(drv, frame).iter())
        .map(|r| r.trim().trim_matches('|').trim())
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// F-wide-cut: in a terminal that draws a glyph of ambiguous width in two cells, Delete of a
/// branch named in Cyrillic at 60 columns prints its line of what is lost whole — its 16 Cyrillic
/// letters laid in two cells each never cut the row with `~` — or does not run. Wrapped by the
/// cells that terminal lays it in, it stands whole on two rows there, and runs.
#[test]
fn x4d_a_cyrillic_lost_line_prints_whole_in_an_ambiguous_wide_terminal() {
    assert_eq!(cells::width(CYRILLIC_LOST), 52, "one full row");
    let mut fx = Fx::wide(cyrillic_delete(), cyrillic_lost, 60, 30);
    let l = fx.boxed("Fake delete-branch");
    let frame = fx.host.covers[0];
    let printed = printed_inside(&fx.drv, frame);
    let runs = pen_of(&l, "[ Run ]") == text_pen();
    assert!(
        printed.contains(CYRILLIC_LOST) || !runs,
        "cut while Run is on:\n{:#?}",
        printed_wide(&fx.drv, frame)
    );
    assert!(runs, "Run is off:\n{:#?}", rows(&l));
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// A line of what is lost two rows long at 100 columns (76 cells inside) as an ambiguous-wide
/// terminal draws it, one as the grid has it: 96 cells, 29 of them Cyrillic letters.
const LONG_CYRILLIC_LOST: &str = "`ветка-исправления-ошибок-разбора` has 12 commits on no other \
                                  branch; 3 files lose their changes";

/// [`fake`]'s plan, its line of what is lost [`LONG_CYRILLIC_LOST`].
fn long_cyrillic_lost(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some(LONG_CYRILLIC_LOST.into());
    }
    Ok(p)
}

/// F-wide-cut: a long line of what is lost full of Cyrillic letters still runs in an
/// ambiguous-wide terminal once the grid holds it: on 40×12 it cannot stand whole and Run is off;
/// grown to 100×30 it wraps by the cells that terminal draws it in, prints whole, Run is on and
/// Enter runs.
#[test]
fn x4d_a_long_cyrillic_lost_line_runs_in_an_ambiguous_wide_terminal_once_it_fits() {
    assert_eq!(cells::width(LONG_CYRILLIC_LOST), 96);
    let d = || {
        let branch = Target::Label(local("ветка-исправления-ошибок-разбора"));
        open(A::DeleteBranch, branch, &repo(), long_cyrillic_lost)
    };
    let mut fx = Fx::wide(d(), long_cyrillic_lost, 40, 12);
    let l = fx.boxed("Fake delete-branch");
    let printed = printed_inside(&fx.drv, fx.host.covers[0]);
    let runs = pen_of(&l, "[ Run ]") == text_pen();
    assert!(
        printed.contains(LONG_CYRILLIC_LOST) || !runs,
        "cut while Run is on:\n{:#?}",
        printed_wide(&fx.drv, fx.host.covers[0])
    );
    fx.drv.resize(100.0 * CELL.x, 30.0 * CELL.y);
    fx.idle(2);
    let l = fx.boxed("Fake delete-branch");
    let frame = fx.host.covers[0];
    assert_eq!(frame.width, 80, "76 cells inside");
    let printed = printed_inside(&fx.drv, frame);
    assert!(
        printed.contains(LONG_CYRILLIC_LOST),
        "{:#?}",
        printed_wide(&fx.drv, frame)
    );
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// F-wide-cut: in the window, and in a terminal that draws a glyph of ambiguous width in one
/// cell, the same Delete stands exactly as before — a pin: the box 56×18 at (1, 5) on 60×30, its
/// line of what is lost the one full row of 52 cells, Run on — and the terminal shows the
/// window's cells.
#[test]
fn x4d_a_cyrillic_lost_line_is_laid_as_before_outside_an_ambiguous_wide_terminal() {
    let mut fx = Fx::new(cyrillic_delete(), cyrillic_lost, 60, 30);
    let l = fx.boxed("Fake delete-branch");
    assert_eq!(fx.host.covers[0], Cells::new(1, 5, 56, 18));
    let all = rows(&l);
    assert_eq!(all[2], format!("║ {CYRILLIC_LOST} ║  "), "{all:#?}");
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    same_in_a_terminal(&fx.drv);
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// F-wide-cut: a box laid out for one terminal is not the one for the other. The same dialog,
/// shown first in a terminal that draws a glyph of ambiguous width in one cell (its line of what
/// is lost one row), then in one that draws it in two: the box is laid out again — what it says it
/// covers is where it stands, a row taller, the line printed whole and Run on — and back in the
/// first, it is the first box again.
#[test]
fn x4d_a_box_laid_for_one_terminal_is_not_kept_for_the_other() {
    let mut fx = Fx::new(cyrillic_delete(), cyrillic_lost, 60, 30);
    let narrow = fx.host.covers.clone();
    cells::set_ambiguous_wide(&fx.drv.ctx, true);
    fx.idle(1);
    let l = fx.boxed("Fake delete-branch");
    let frame = fx.host.covers[0];
    assert_eq!(
        l.buf.area,
        frame.union(fx.host.covers[1]).union(fx.host.covers[2])
    );
    let printed = printed_inside(&fx.drv, frame);
    assert!(
        printed.contains(CYRILLIC_LOST),
        "{:#?}",
        printed_wide(&fx.drv, frame)
    );
    assert_eq!(frame.height, narrow[0].height + 1, "the line on two rows");
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    cells::set_ambiguous_wide(&fx.drv.ctx, false);
    fx.idle(1);
    assert_eq!(fx.host.covers, narrow);
}

/// [`fake`]'s plan, its line of what is lost naming a branch with two box lines in a row, which a
/// terminal's printer takes for sopen's own frame and so ends the run of letters before them
/// (`term::chrome`).
fn box_line_lost(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some("`ветка──исправления` has 2 commits on no other branch".into());
    }
    Ok(p)
}

/// F-wide-cut: Run follows the printer, not a count of cells. A branch named `ветка──исправления`
/// in an ambiguous-wide terminal: the printer ends a run at the box lines, so `ветка` has no blank
/// to move into and is cut, however the line is wrapped — the dialog does not run there, on any
/// grid (two rows at 60×30, one at 100×40), and says so first, whole and in the error colour:
/// [`dialogs::CUT_HERE`], never that the window is too small or too short. In a window it runs.
#[test]
fn x4d_a_lost_line_the_printer_cuts_never_runs_in_an_ambiguous_wide_terminal() {
    let d = || {
        let branch = Target::Label(local("ветка──исправления"));
        open(A::DeleteBranch, branch, &repo(), box_line_lost)
    };
    for (cols, rows) in [(60, 30), (100, 40)] {
        let mut fx = Fx::wide(d(), box_line_lost, cols, rows);
        let l = fx.boxed("Fake delete-branch");
        let printed = printed_inside(&fx.drv, fx.host.covers[0]);
        assert!(!printed.contains("ветка"), "the printer cuts it: {printed}");
        let all = inside(&l);
        let first = |text: &str| all.find(text).unwrap_or(usize::MAX);
        assert!(
            first(dialogs::CUT_HERE) < first("has 2 commits"),
            "{cols}×{rows}, said first: {all}"
        );
        assert!(
            printed.contains(dialogs::CUT_HERE),
            "printed whole: {printed}"
        );
        assert_eq!(pen_of(&l, "this terminal cuts"), error_pen());
        assert!(!all.contains(dialogs::TOO_SHORT), "{all}");
        assert!(!all.contains(dialogs::LOST_UNSHOWN), "{all}");
        assert_eq!(
            pen_of(&l, "[ Run ]"),
            weak_pen(),
            "Run is off on {cols}×{rows}"
        );
        fx.press(Key::Enter);
        fx.frame(vec![down(Key::Enter)]);
        assert!(fx.host.ends.is_empty(), "ran: {:?}", fx.host.ends);
    }
    let mut fx = Fx::new(d(), box_line_lost, 60, 30);
    assert_eq!(
        pen_of(&fx.boxed("Fake delete-branch"), "[ Run ]"),
        text_pen()
    );
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// The panel showing Delete of `ветка-исправления` ([`cyrillic_delete`]) on a 60-column grid, in
/// an ambiguous-wide terminal or not (`wide`), after two passes: what the panel says its dialog
/// covers ([`GitView::covered`]) and the box's layer of cells.
fn panel_with_cyrillic_delete(wide: bool) -> (super::tests::Fx, Vec<Cells>, Arc<Layer>) {
    let mut view = super::tests::fixture_view();
    view.set_repo(repo());
    let mut fx = super::tests::Fx::new(60.0 * CELL.x, 600.0, view);
    cells::set_ambiguous_wide(&fx.drv.ctx, wide);
    let target = Target::Label(local("ветка-исправления"));
    let opened = Opened::Dialog(Box::new(cyrillic_delete()));
    assert!(fx.host.view.opened(opened, target).is_empty());
    fx.idle();
    fx.idle();
    let covered = fx.host.view.covered(&Grid::over(fx.host.rect));
    assert_eq!(covered.len(), 3, "the box and its shadow");
    let l = boxed(&fx.drv, "Fake delete-branch").expect("the dialog in cells");
    (fx, covered, l)
}

/// F-wide-cut: in the panel, what it says its open dialog covers (`GitView::covered`, which the
/// panel and the other side blank first) is the box the terminal it is shown in lays out — in an
/// ambiguous-wide one a row taller than in the window, its line of what is lost on two rows — and
/// the panel is blank under all of it.
#[test]
fn x4d_the_panel_blanks_under_its_dialog_as_the_terminal_lays_it() {
    let (_, narrow, _) = panel_with_cyrillic_delete(false);
    let (fx, covered, l) = panel_with_cyrillic_delete(true);
    assert_eq!(l.buf.area, covered[0].union(covered[1]).union(covered[2]));
    assert_eq!(
        covered[0].height,
        narrow[0].height + 1,
        "the line on two rows"
    );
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
}

/// [`cyrillic_lost`]'s plan as the real Delete of `ветка-исправления` words it (03 §8.1): its
/// title, what changes, the backup and the command lines name the branch.
fn cyrillic_plan(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = cyrillic_lost(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.title = "Delete branch ветка-исправления".into();
        c.changes = vec!["ветка-исправления: b4fb4eed → deleted".into()];
        c.backups = vec!["heads/ветка-исправления".into()];
        c.commands = vec![
            "backup heads/ветка-исправления, manifest under refs/sopen-backup/<stamp>/".into(),
            "git branch -d 'ветка-исправления'".into(),
        ];
    }
    Ok(p)
}

/// F-wide-cut: in an ambiguous-wide terminal the plan's rows — what Run does — and the box's
/// title print whole too. Delete of `ветка-исправления` at 60 columns, its plan worded as the real
/// one: the Changes row, the backup and both command lines print every word, the title prints
/// without the printer's `~`, and Run is on.
#[test]
fn x4d_the_plan_and_the_title_print_whole_in_an_ambiguous_wide_terminal() {
    let branch = Target::Label(local("ветка-исправления"));
    let d = open(A::DeleteBranch, branch, &repo(), cyrillic_plan);
    let fx = Fx::wide(d, cyrillic_plan, 60, 30);
    let l = fx.boxed("Delete branch");
    let frame = fx.host.covers[0];
    let printed = printed_wide(&fx.drv, frame);
    let all = printed_inside(&fx.drv, frame);
    for line in [
        "ветка-исправления: b4fb4eed → deleted",
        "heads/ветка-исправления",
        "backup heads/ветка-исправления, manifest under refs/sopen-backup/<stamp>/",
        "git branch -d 'ветка-исправления'",
    ] {
        assert!(all.contains(line), "{line:?} cut:\n{printed:#?}");
    }
    assert!(
        printed[0].contains(" Delete branch ветка-исправления ") && !printed[0].contains('~'),
        "the title: {:?}",
        printed[0]
    );
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
}

/// [`fake`]'s plan whose line of what is lost names no branch, and whose Changes row names one
/// with two box lines in a row, which a terminal's printer takes for sopen's own frame.
fn box_line_plan(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some("2 commits on no other branch".into());
        c.changes = vec!["ветка──исправления: b4fb4eed → deleted".into()];
    }
    Ok(p)
}

/// F-wide-cut, F-wide-rest: a row of the plan — what Run does — is held to the printer as it is
/// drawn. Its Changes row naming `ветка──исправления` is drawn in an ambiguous-wide terminal with
/// the stand-in that printer sends for a box line it takes for a frame's (`-`), so the run goes
/// on: it prints whole, `ветка--исправления`, and the box runs, as in the window.
#[test]
fn x4d_a_plan_row_with_box_lines_prints_whole_and_runs_in_an_ambiguous_wide_terminal() {
    let d = || {
        let branch = Target::Label(local("ветка──исправления"));
        open(A::DeleteBranch, branch, &repo(), box_line_plan)
    };
    let mut fx = Fx::wide(d(), box_line_plan, 60, 30);
    let l = fx.boxed("Fake delete-branch");
    let printed = printed_inside(&fx.drv, fx.host.covers[0]);
    assert!(
        printed.contains("ветка--исправления: b4fb4eed → deleted"),
        "printed whole: {printed}"
    );
    assert!(!printed.contains(dialogs::CUT_HERE), "{printed}");
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    let screen = same_in_a_terminal(&fx.drv);
    let frame = fx.host.covers[0];
    assert!((frame.top()..frame.bottom()).all(|y| term::prints_whole(&screen.buf, y)));
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );

    let mut fx = Fx::new(d(), box_line_plan, 60, 30);
    assert_eq!(
        pen_of(&fx.boxed("Fake delete-branch"), "[ Run ]"),
        text_pen()
    );
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// [`overwrite`]'s plan, deleting `refname` on origin: its §8.4 warning in the error colour names
/// it.
fn remote_delete_of(refname: &'static str) -> Planner {
    fn plan_for(action: &Action, repo: &Repo, refname: &str) -> Result<Plan, Refused> {
        let mut p = overwrite(action, repo)?;
        if let Step::Remote(change) = &mut p.steps[0] {
            change.refname = refname.into();
        }
        Ok(p)
    }
    match refname {
        "refs/heads/ветка-исправления" => {
            |a, r| plan_for(a, r, "refs/heads/ветка-исправления")
        }
        _ => |a, r| plan_for(a, r, "refs/heads/ветка──исправления"),
    }
}

/// F-wide-cut: a row of the plan outside the text's colour — Delete on a remote's §8.4 warning,
/// in the error colour — is drawn in an ambiguous-wide terminal as a text's row is, its blanks
/// in its own colour, so its letters laid in two cells move into them: for
/// `origin/ветка-исправления` the warning prints whole, red, and Run is on. Its `──` variant is
/// drawn with the stand-in the printer sends for a box line it takes for a frame's (F-wide-rest):
/// it prints whole too, `ветка--исправления`, and the box runs.
#[test]
fn x4d_a_red_plan_row_prints_whole_in_an_ambiguous_wide_terminal() {
    let warning = "deletes refs/heads/ветка-исправления on origin, with a lease on the value read \
                   at Run";
    let planner = remote_delete_of("refs/heads/ветка-исправления");
    let target = Target::Label(remote_label("origin/ветка-исправления"));
    let d = open(A::DeleteRemoteBranch, target, &repo(), planner);
    let fx = Fx::wide(d, planner, 60, 30);
    let l = fx.boxed("Fake delete-remote-branch");
    let printed = printed_inside(&fx.drv, fx.host.covers[0]);
    assert!(
        printed.contains(warning),
        "cut:\n{:#?}",
        printed_wide(&fx.drv, fx.host.covers[0])
    );
    assert_eq!(pen_of(&l, "deletes refs/heads/"), error_pen());
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    assert!(!printed.contains(dialogs::CUT_HERE), "{printed}");

    let planner = remote_delete_of("refs/heads/ветка──исправления");
    let target = Target::Label(remote_label("origin/ветка──исправления"));
    let d = open(A::DeleteRemoteBranch, target, &repo(), planner);
    let mut fx = Fx::wide(d, planner, 60, 30);
    let l = fx.boxed("Fake delete-remote-branch");
    let printed = printed_inside(&fx.drv, fx.host.covers[0]);
    let warning = warning.replace("ветка-", "ветка--");
    assert!(printed.contains(&warning), "{printed}");
    assert!(!printed.contains(dialogs::CUT_HERE), "{printed}");
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    fx.press(Key::Enter);
    assert!(
        matches!(&fx.host.ends[..], [DialogEnd::Run { .. }]),
        "{:?}",
        fx.host.ends
    );
}

/// A Changes row one word long — no blank in it before `ветка──исправления` — 28 cells before
/// `ветка`: wrapped two cells in, it is split hard after `ветка` on a row of 38 or 39 cells, and
/// after `ветка─` on one of 40.
fn hard_split(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        let word = format!("refs/heads/{}ветка──исправления", "a".repeat(17));
        c.changes = vec![format!("{word}: b4fb4eed → deleted")];
    }
    Ok(p)
}

/// F-wide-cut, F-wide-rest: Run follows the width a plan row is wrapped at, judged as the row is
/// drawn there. In an ambiguous-wide terminal the Changes row of [`hard_split`] is split hard
/// after `ветка` at 48 columns (40 inside) and after `ветка─` at 50 (42 inside), where the box
/// line, drawn as the stand-in the printer sends for it, ends no run: at both, every row prints
/// whole and the box runs. Resized back and forth, each time.
#[test]
fn x4d_run_follows_the_width_a_plan_row_is_split_at() {
    let d = open(
        A::DeleteBranch,
        Target::Label(local("x")),
        &repo(),
        hard_split,
    );
    let mut fx = Fx::wide(d, hard_split, 48, 40);
    for (cols, runs) in [(48u16, true), (50, true), (48, true), (50, true)] {
        fx.drv.resize(f32::from(cols) * CELL.x, 40.0 * CELL.y);
        fx.idle(2);
        let l = fx.boxed("Fake delete-branch");
        let printed = printed_inside(&fx.drv, fx.host.covers[0]);
        let pen = if runs { text_pen() } else { weak_pen() };
        assert_eq!(pen_of(&l, "[ Run ]"), pen, "{cols} columns:\n{printed}");
        assert_eq!(printed.contains(dialogs::CUT_HERE), !runs, "{printed}");
        assert_eq!(printed.contains("ветка"), runs, "{printed}");
    }
}

// ---------------------------------------------------------------------------------------------
// F-box-jump: a row there only while the plan's reads are on their way (`not read yet: …`) is cut
// to the plan's width, never past the box, and never widens it: a box keeps the width its plan's
// rows that last gave it while it waits and as its reads land; every other row widens it as before.

/// The end of [`unread_clean`]'s line, which no box shows.
const UNREAD_END: &str = "and the rest of the read's words";

/// [`reads`], its refusal far wider than the widest box: `not read yet:` and a line of Clean's read
/// with paths after it.
fn unread_clean(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    match repo.seen.get(&ls_files()) {
        None => Err(Refused(format!(
            "not read yet: git ls-files -z --others --exclude-standard --directory -- {} {UNREAD_END}",
            "build/output/".repeat(4)
        ))),
        Some(_) => reads(action, repo),
    }
}

/// F-box-jump: Clean's box while its read is on its way — `not read yet: …` far wider than the
/// widest box, cut to the plan's width, never past the box, on one row — is as wide as once the
/// read lands and the plan shows, the nominal 72 cells inside (it was 76, then 72).
#[test]
fn f_box_jump_an_action_s_box_keeps_its_width_as_its_reads_land() {
    let d = open(A::Clean, Target::Uncommitted, &dirty(), unread_clean);
    let mut fx = Fx::new(d, unread_clean, 100, 30);
    let waiting = rows(&fx.boxed("Remove untracked files")).join("\n");
    assert!(waiting.contains("not read yet: git ls-files"), "{waiting}");
    assert!(!waiting.contains(UNREAD_END), "cut: {waiting}");
    let before = fx.host.covers[0].width;
    fx.dialog_mut().set_repo(with_read("a.txt"));
    fx.idle(2);
    let shown = rows(&fx.boxed("Fake clean")).join("\n");
    assert!(shown.contains("removes a.txt"), "{shown}");
    assert_eq!(
        [before, fx.host.covers[0].width],
        [76, 76],
        "{waiting}\n{shown}"
    );
}

/// [`long`]'s plan — a command line far longer than a row — except Clean without its folders, which
/// waits for a read of its own: an option that adds a read, as Reset's `hard` adds `ls-tree`.
fn long_unless_files(action: &Action, repo: &Repo) -> Result<Plan, Refused> {
    let files = matches!(action, Action::Clean { folders: false });
    match repo.seen.get(&ls_files()) {
        None if files => Err(Refused("not read yet: git ls-files --others".into())),
        _ => long(action, repo),
    }
}

/// F-box-jump: a box whose plan wants more than the nominal width — 76 cells inside — keeps it
/// when an option makes the plan wait for a read (`not read yet: …`, shorter than the box: the
/// rows that wait want what the plan's rows that last wanted) and once that lands: it never
/// narrows to the nominal 72 and back.
#[test]
fn f_box_jump_an_option_that_waits_keeps_a_wide_box_s_width() {
    let planner = long_unless_files;
    let d = open(A::Clean, Target::Uncommitted, &dirty(), planner);
    let mut fx = Fx::new(d, planner, 100, 30);
    let mut widths = vec![fx.host.covers[0].width];
    fx.focus(choice_id(dialogs::row_id(0), 0));
    fx.frame(space());
    assert_eq!(fx.draft(), Action::Clean { folders: false });
    fx.idle(2);
    let waiting = rows(&fx.boxed("Remove untracked files")).join("\n");
    assert!(waiting.contains("not read yet: git ls-files"), "{waiting}");
    widths.push(fx.host.covers[0].width);
    fx.dialog_mut().set_repo(with_read("a.txt"));
    fx.idle(2);
    let shown = rows(&fx.boxed("Long clean")).join("\n");
    widths.push(fx.host.covers[0].width);
    assert_eq!(widths, [80; 3], "{waiting}\n{shown}");
}

/// F-box-jump: a box whose plan waits for no read is laid out as before — a refusal that lasts and
/// a command line, each wider than the nominal width, widen it to the widest box (76 cells inside
/// on a grid of 100) and wrap there, whole.
#[test]
fn f_box_jump_a_row_that_lasts_still_widens_the_box() {
    const END: &str = "the end of the path";
    fn in_the_way(_: &Action, _: &Repo) -> Result<Plan, Refused> {
        let path = "build/output/".repeat(6);
        Err(Refused(format!(
            "an ignored file is in the way: {path}{END}"
        )))
    }
    let cases: [(Planner, &str, &str); 2] = [
        (in_the_way, "Remove untracked files", END),
        (long, "Long clean", "word word"),
    ];
    for (planner, title, end) in cases {
        let d = open(A::Clean, Target::Uncommitted, &dirty(), planner);
        let fx = Fx::new(d, planner, 100, 30);
        let shown = rows(&fx.boxed(title)).join("\n");
        assert_eq!(fx.host.covers[0].width, 80, "{shown}");
        assert!(shown.contains(end), "whole: {shown}");
    }
}

/// F-box-jump: the real planners refuse a plan whose read is not in yet in the words the dialogs
/// cut (`not read yet: …`, [`dialogs::plan_rows`]): `actions::plan`'s Clean and `rebase::plan`'s
/// Reword on a repository that holds no read; a refusal that lasts is not cut.
#[test]
fn f_box_jump_the_real_planners_wait_in_the_words_the_dialogs_cut() {
    use crate::git::rebase::{self, Edit, Quick};
    let clean = crate::git::actions::plan(&Action::Clean { folders: false }, &dirty());
    let reword = Edit::Quick(Quick::Reword {
        commit: oid('c'),
        message: "third".into(),
    });
    let reword = rebase::plan(&reword, &repo());
    for planned in [clean, reword] {
        let rows = dialogs::plan_rows(None, Some(&planned));
        assert!(
            matches!(&rows[..], [row] if row.text.starts_with("not read yet: git ") && row.transient),
            "{rows:?}"
        );
    }
    let lasting = dialogs::plan_rows(
        None,
        Some(&refuse(
            &Action::Fetch {
                prune: false,
                prune_tags: false,
            },
            &repo(),
        )),
    );
    assert!(
        matches!(&lasting[..], [row] if !row.transient),
        "{lasting:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// F-wide-rest: a line of what is lost holding a box line, in an ambiguous-wide terminal.

/// [`fake`]'s plan, its line of what is lost naming `ветка` with a box line the printer takes
/// for a frame's — two in a row, one between blanks, one cell wide everywhere — or with one
/// between two letters, a name's.
fn lost_with(action: &Action, repo: &Repo, name: &str) -> Result<Plan, Refused> {
    let mut p = fake(action, repo)?;
    if let Some(c) = &mut p.confirm {
        c.loses = Some(format!("`{name}` has 2 commits on no other branch"));
    }
    Ok(p)
}

fn lost_two_lines(a: &Action, r: &Repo) -> Result<Plan, Refused> {
    lost_with(a, r, "ветка──исправления")
}

fn lost_spaced_line(a: &Action, r: &Repo) -> Result<Plan, Refused> {
    lost_with(a, r, "ветка ─ исправления")
}

fn lost_one_cell_lines(a: &Action, r: &Repo) -> Result<Plan, Refused> {
    lost_with(a, r, "ветка╌╌исправления")
}

fn lost_inside_line(a: &Action, r: &Repo) -> Result<Plan, Refused> {
    lost_with(a, r, "ветка─исправления")
}

/// F-wide-rest: Run is on only if the line of what is lost prints whole — judged as the printer
/// lays the text as written, never by its stand-ins. Delete of a branch whose line of what is
/// lost holds a box line, in an ambiguous-wide terminal at 60×30 and 100×40: where the box runs,
/// every row of it prints whole and the line is there as written; where it does not, it says
/// [`dialogs::CUT_HERE`] first, in the error colour, and the line shows as the printer cuts it —
/// never Run on with the line cut. A box line between two letters is the name's: that box runs.
#[test]
fn f_wide_rest_run_is_on_only_where_the_lost_line_prints_whole() {
    let cases: [(Planner, &str, bool); 4] = [
        (lost_two_lines, "ветка──исправления", false),
        (lost_spaced_line, "ветка ─ исправления", false),
        (lost_one_cell_lines, "ветка╌╌исправления", false),
        (lost_inside_line, "ветка─исправления", true),
    ];
    for (planner, name, runs) in cases {
        for (cols, rows) in [(60, 30), (100, 40)] {
            let d = open(
                A::DeleteBranch,
                Target::Label(local(name)),
                &repo(),
                planner,
            );
            let fx = Fx::wide(d, planner, cols, rows);
            let l = fx.boxed("Fake delete-branch");
            let on = pen_of(&l, "[ Run ]") == text_pen();
            assert_eq!(on, runs, "{name:?} at {cols}×{rows}");
            let screen = same_in_a_terminal(&fx.drv);
            let frame = fx.host.covers[0];
            let printed = printed_inside(&fx.drv, frame);
            let cut = (frame.top()..frame.bottom()).any(|y| !term::prints_whole(&screen.buf, y));
            if on {
                assert!(!cut, "{name:?}: Run on, a row cut: {printed}");
                assert!(printed.contains(name), "{name:?}: {printed}");
            } else {
                assert!(printed.contains(dialogs::CUT_HERE), "{name:?}: {printed}");
                assert_eq!(pen_of(&l, "this terminal cuts"), error_pen());
                // As the printer lays it as written: cut before the letters' blanks.
                assert!(!printed.contains("ветка"), "{name:?} shows cut: {printed}");
            }
        }
    }
}

fn lost_shaded(a: &Action, r: &Repo) -> Result<Plan, Refused> {
    lost_with(a, r, "é` ░tmp `x")
}

/// F-wide-rest 3: a line of what is lost that prints whole as written runs, and is drawn as
/// written there too: `░`, which the printer sends as it is, shows as `░`, never as a stand-in —
/// the owner reads in full what Run loses, as the printer lays that very text.
#[test]
fn f_wide_rest_a_lost_line_that_runs_is_drawn_as_written() {
    let d = open(
        A::DeleteBranch,
        Target::Label(local("x")),
        &repo(),
        lost_shaded,
    );
    let fx = Fx::wide(d, lost_shaded, 60, 30);
    let l = fx.boxed("Fake delete-branch");
    assert_eq!(pen_of(&l, "[ Run ]"), text_pen(), "Run is on");
    let printed = printed_inside(&fx.drv, fx.host.covers[0]);
    // As the printer lays it: `é` in the blank before `░`, which ends its run.
    assert!(printed.contains("`é`░tmp `x` has 2 commits"), "{printed}");
    assert!(!printed.contains(".tmp"), "{printed}");
}
