//! F-tree-viewer-esc's tests: a viewer over the directory tree has the keys (04 §3 rule 4: a key
//! acts in the contexts its row names) — Esc leaves the viewer, and the tree is still open with its
//! bar where it was, ready for its own keys again; an arrow, a letter, Enter, F10 and F1 are the
//! viewer's, never the tree's underneath, and the status row is the viewer's. A viewer stands over
//! the tree when a switch's state carries both (10 §7.4: the tree, then the viewer, opened on the
//! receiving side once the tree's rows have been on screen, its part carried or not), when the
//! editor over the tree shows its file (F4, 12 §6.4), which puts the tree back first, or when a
//! git panel's diff asked for before F10 lands after it. The editor over the tree holds the tree
//! put away (12 §6.1): none of its keys reach the tree either, and its Esc leaves it for the tree.
//! While a viewer or the editor is still on its way over the tree (F4's opening, the editor's
//! whole read) the tree takes no key either, as the list takes none (`Browser::run`): Esc stops
//! what is on its way, and the tree stays. The tree's worker held at its connect stands for a
//! loaded machine, where the tree's first reads take longer than the put-back's next steps.
//!
//! One thing of the tree's still acts under a viewer, on purpose: an Enter on a link row whose
//! target resolves once a viewer is up lists that target and closes the tree (`tree_pass`). It is
//! reachable — a git diff that lands after F10 and after that Enter — and carried out because it
//! is the owner's own Enter, not a key the viewer was given.
//!
//! F-tree-status's tests, on the same fixtures: a result set while the tree is open (Esc's
//! `cancelled; …`, a launch's, a file operation's) is said on the status row, over the tree's
//! hint, until the tree's next key or click brings the hint back — only once the row has drawn it,
//! so a key never takes one unseen; 05 §6.2's cap line and the F-key switch's line stay over it,
//! the cap line says why a tree opened at the cap has no rows, and a switch's bar line not found
//! here is said once, the editor's leaving too (`Browser::status_line`). The cap comes from the
//! watchdog pool's own clock (`Pool::advance`), the tree's reads keeping the real 2 s.

use super::s2::{small, Gx};
use super::s5::{open_tree, with_tree, Tree5};
use super::s7::{odd_fs, Odd};
use super::*;
use crate::git::history::fixture;
use crate::gui::browser::ops::Changed;
use crate::gui::browser::switch_state::{
    EditorFocus, EditorState, SwitchState, TreeFolder, TreeState, ViewerState,
};
use crate::remote::treefs::{Budget, Disk, FsStat, Listing, Live, Mounts, Resolved};
use crate::tree::watchdog::{Job, Pool, Then, Timing, MAX_CALLS};

/// The status row's words, anywhere on screen.
fn on_screen(fx: &Fx, words: &str) -> bool {
    fx.drv.texts().iter().any(|(_, _, t)| t.contains(words))
}

/// The tree's own status-row hint (05 §1), as it starts.
const TREE_HINT: &str = "Enter list it · → open · ← close";

/// The viewer's status-row hint over the tree: Esc and F3 go back to the tree.
const BACK_TO_THE_TREE: &str = "Esc or F3 back to the tree · F4 edit · Shift+F4 VS Code / Zed";

/// The tree's bar as the owner sees it: the row's id, its index and the first row on screen.
fn tree_bar(fx: &Fx) -> (usize, usize, usize) {
    let t = fx.b.tree.as_ref().expect("the tree is open");
    let id = t.view.bar_row().expect("a row under the bar").id;
    (id, t.view.bar, t.view.top)
}

/// The fixture's state with the tree open on the active side, `edit` with it.
fn with_the_tree(fx: &Fx, edit: impl FnOnce(&mut SwitchState)) -> SwitchState {
    let mut state = fx.b.take_state(&fx.drv.ctx);
    state.panels[state.active].tree = true;
    edit(&mut state);
    state
}

/// A browser not drawn yet on `fx`'s folder, its tree read by [`with_tree`], given `state` as
/// HOST's switched window, or the terminal coming back, is given one (10 §7.4); then passes until
/// it is ready.
fn given(fx: &mut Fx, state: SwitchState) -> Tree5 {
    given_on(fx, state, local_connect())
}

/// [`given`], its viewers' connections made by `connect`.
fn given_on(fx: &mut Fx, state: SwitchState, connect: Connect) -> Tree5 {
    let t5 = not_drawn_on(fx, connect);
    fx.b.give_state(state).expect("the state is this machine's");
    fx.settle();
    t5
}

/// A browser not drawn yet on `fx`'s folder, its tree read by [`with_tree`], its viewers'
/// connections made by `connect`.
fn not_drawn_on(fx: &mut Fx, connect: Connect) -> Tree5 {
    fx.drv = Driver::new(1000.0, 700.0);
    fx.b = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect,
        label: None,
        destination: None,
        abs: fx.root.clone(),
        cache: fx.cache.clone(),
        state_dir: fx._tmp.path().join("state"),
        launch: Arc::new(|abs: &str, _: bool| Ok(format!("opened {abs}"))),
        git: None,
    });
    let root = fx.root.clone();
    with_tree(fx, &root)
}

/// The tree's worker held at its connect, so the tree has no rows, until this goes — as a
/// loaded machine leaves it for longer than the put-back's next steps take.
struct NoRowsYet(Gate);

impl Drop for NoRowsYet {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// The worker of every tree `fx`'s browser opens from now on held ([`NoRowsYet`]).
fn no_rows_yet(fx: &mut Fx) -> NoRowsYet {
    let gate = Gate::default();
    let (made, at) = (fx.b.tree_connect.clone(), gate.clone());
    fx.b.tree_connect = Arc::new(move |closed: &AtomicBool| {
        at.hold();
        made(closed)
    });
    NoRowsYet(gate)
}

/// The tree's rows have come — given to its view, 05 §5 done — whether or not they were drawn.
fn rows_came(b: &Browser) -> bool {
    b.tree.as_ref().is_some_and(|t| {
        t.rows_given && matches!(&t.model, super::super::TreeModel::Open(m) if m.built())
    })
}

/// The viewer on screen is ready.
fn viewer_ready(b: &Browser) -> bool {
    (b.viewer.as_ref()).is_some_and(|v| v.embedded.window.ready() && v.views.settled())
}

/// [`given`] with the tree's worker held ([`NoRowsYet`]): passes until the put-back has opened
/// the tree, then many more than its later steps take (a pass each).
fn given_no_rows_yet(fx: &mut Fx, state: SwitchState) -> (Tree5, NoRowsYet) {
    let t5 = not_drawn_on(fx, local_connect());
    let held = no_rows_yet(fx);
    fx.b.give_state(state).expect("the state is this machine's");
    held.0.reached_running(fx);
    fx.drv.idle(&mut fx.b, 20);
    (t5, held)
}

/// The fixture's state with the tree open and `notes.txt`'s viewer over it.
fn notes_over_the_tree(fx: &Fx) -> SwitchState {
    let file = format!("{}/notes.txt", fx.root);
    with_the_tree(fx, |s| {
        s.viewer = Some(ViewerState {
            file,
            view: 1,
            place: None,
            encoding: None,
            wrap: None,
            revision: false,
        })
    })
}

/// The tree open on the left and `notes.txt`'s viewer over it, as a switch's state gives both.
fn viewer_over_the_tree() -> (Fx, Tree5) {
    let mut fx = fixture();
    let state = notes_over_the_tree(&fx);
    let t5 = given(&mut fx, state);
    assert!(fx.b.tree.is_some(), "the tree is open");
    assert!(fx.b.viewer.is_some(), "the viewer is over it");
    assert!(fx.drv.find_text("plain notes").is_some(), "the file shows");
    (fx, t5)
}

/// The viewer and the tree under it as they were: neither left, the tree's bar unmoved.
fn both_kept(fx: &Fx, bar: (usize, usize, usize), key: &str) {
    assert!(fx.b.viewer.is_some(), "{key}: the viewer is still up");
    assert!(fx.b.tree.is_some(), "{key}: the tree is still open");
    assert_eq!(tree_bar(fx), bar, "{key}: the tree's bar did not move");
}

/// Esc leaves the viewer, and only the viewer: the tree is open with its bar where it was, and
/// the next key is the tree's again.
#[test]
fn esc_in_a_viewer_over_the_tree_leaves_only_the_viewer() {
    let (mut fx, _t5) = viewer_over_the_tree();
    let bar = tree_bar(&fx);
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none(), "Esc left the viewer");
    assert!(fx.b.tree.is_some(), "the tree is still open");
    assert_eq!(tree_bar(&fx), bar, "its bar where it was");
    assert_eq!(fx.b.shown.clone().unwrap()[0], view::Content::Tree);
    // The tree has the keyboard back.
    fx.key(Key::ArrowDown);
    assert_ne!(tree_bar(&fx).1, bar.1, "↓ moves the tree's bar now");
}

/// An arrow in the viewer is the viewer's.
#[test]
fn an_arrow_in_a_viewer_over_the_tree_never_moves_the_trees_bar() {
    let (mut fx, _t5) = viewer_over_the_tree();
    let bar = tree_bar(&fx);
    fx.key(Key::ArrowDown);
    both_kept(&fx, bar, "↓");
}

/// A typed letter is the viewer's: the tree's bar does not jump to the next row with it.
#[test]
fn a_letter_in_a_viewer_over_the_tree_never_jumps_the_trees_bar() {
    let (mut fx, _t5) = viewer_over_the_tree();
    let bar = tree_bar(&fx);
    // `beta` is a row of the tree, below the bar on `~`.
    fx.typed("b");
    both_kept(&fx, bar, "b");
}

/// Enter in the viewer never lists the tree's row in the panel under it (nor closes the tree).
#[test]
fn enter_in_a_viewer_over_the_tree_never_lists_the_trees_row() {
    let (mut fx, _t5) = viewer_over_the_tree();
    let bar = tree_bar(&fx);
    let dir = fx.b.panels[0].dir.clone();
    fx.key(Key::Enter);
    fx.settle();
    both_kept(&fx, bar, "Enter");
    assert_eq!(fx.b.panels[0].dir, dir, "the panel's folder is as it was");
}

/// F10 in the viewer never closes the tree under it.
#[test]
fn f10_in_a_viewer_over_the_tree_never_closes_it() {
    let (mut fx, _t5) = viewer_over_the_tree();
    let bar = tree_bar(&fx);
    fx.key(Key::F10);
    both_kept(&fx, bar, "F10");
}

/// F1 in the viewer lists the viewer's keys, never the tree's under it; Esc closes the help and
/// leaves both as they were.
#[test]
fn f1_in_a_viewer_over_the_tree_lists_the_viewers_keys() {
    let (mut fx, _t5) = viewer_over_the_tree();
    let bar = tree_bar(&fx);
    fx.key(Key::F1);
    fx.drv.idle(&mut fx.b, 2);
    assert!(crate::gui::help::is_open(&fx.drv.ctx));
    assert!(fx.drv.find_text("Keys in the viewer").is_some());
    assert!(fx.drv.find_text("Keys in the directory tree").is_none());
    fx.key(Key::Escape);
    assert!(!crate::gui::help::is_open(&fx.drv.ctx));
    both_kept(&fx, bar, "F1");
}

/// The status row over the tree is the viewer's — its keys, never the tree's hint for keys the
/// tree does not take under it; the viewer gone, the tree's row is back.
#[test]
fn the_status_row_of_a_viewer_over_the_tree_is_the_viewers() {
    let (mut fx, _t5) = viewer_over_the_tree();
    assert_eq!(fx.b.status_line().text, BACK_TO_THE_TREE);
    assert!(
        on_screen(&fx, BACK_TO_THE_TREE),
        "the viewer's keys on the row"
    );
    assert!(!on_screen(&fx, TREE_HINT), "not the tree's");
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none() && fx.b.tree.is_some());
    let said = fx.b.status_line().text;
    assert!(said.starts_with(TREE_HINT), "the tree's row again: {said}");
    assert!(on_screen(&fx, TREE_HINT));
}

/// The put-back opens the tree, then what stands over it (10 §7.4) — for a state without the
/// tree's part too (its sender's tree had no rows yet, or the part was left out to fit): no
/// viewer over a tree whose rows were never on screen, which under it would never be told its
/// screen, so the window would never settle. The rows come: the viewer opens over them, and the
/// window settles.
#[test]
fn a_viewer_given_over_the_tree_waits_for_its_rows() {
    let mut fx = fixture();
    let state = notes_over_the_tree(&fx);
    let (_t5, held) = given_no_rows_yet(&mut fx, state);
    assert!(fx.b.tree.is_some(), "the tree is open");
    assert!(
        fx.b.opening.is_none() && fx.b.viewer.is_none(),
        "no viewer on its way over a tree without rows"
    );
    drop(held);
    fx.settle();
    assert!(fx.b.viewer.is_some(), "the viewer is over the tree");
    assert!(fx.drv.find_text("plain notes").is_some(), "the file shows");
    let bar = tree_bar(&fx);
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none() && fx.b.tree.is_some());
    assert_eq!(tree_bar(&fx), bar, "its bar where it was");
}

/// The switch's state of xtools's editor on `file`, the caret at its start.
fn editor_on(file: String) -> EditorState {
    EditorState {
        file,
        encoding: None,
        guessed: false,
        caret: 0,
        anchor: None,
        range: None,
        top: 0,
        ovr: false,
        tab: view::Tab::Dir,
        focus: EditorFocus::Text,
        column: true,
        wide: false,
    }
}

/// The tree open and xtools's editor on `notes.txt` over it, as a switch's state gives both.
fn editor_over_the_tree() -> (Fx, Tree5) {
    editor_over_the_tree_on("notes.txt", local_connect())
}

/// [`editor_over_the_tree`] on `name` (written into the folder when it is not there), the
/// viewers' connections made by `connect` (the editor's read of a file on this machine makes
/// none).
fn editor_over_the_tree_on(name: &str, connect: Connect) -> (Fx, Tree5) {
    let mut fx = fixture();
    let file = format!("{}/{name}", fx.root);
    if !Path::new(&file).exists() {
        std::fs::write(&file, "plain words\n").unwrap();
    }
    let state = with_the_tree(&fx, |s| s.editor = Some(editor_on(file)));
    let t5 = given_on(&mut fx, state, connect);
    assert!(fx.b.editing.is_some(), "the editor is open");
    (fx, t5)
}

/// The tree the editor put away (12 §6.1): its bar as [`tree_bar`] reads it.
fn put_away_bar(fx: &Fx) -> (usize, usize, usize) {
    let e = fx.b.editing.as_ref().expect("the editor is open");
    let t = e
        .tree_was
        .as_ref()
        .expect("the tree is put away under the editor");
    let id = t.view.bar_row().expect("a row under the bar").id;
    (id, t.view.bar, t.view.top)
}

/// The editor over the tree: the tree is put away, so an arrow and a letter are the editor's
/// (the letter is typed into the file) and the tree's bar stays; the editor gone, the tree is back
/// as it was.
#[test]
fn the_editor_over_the_tree_keeps_every_key_from_it() {
    let (mut fx, _t5) = editor_over_the_tree();
    assert!(fx.b.tree.is_none(), "no tree pass while the editor is open");
    let bar = put_away_bar(&fx);
    fx.key(Key::ArrowDown);
    fx.typed("b");
    assert_eq!(put_away_bar(&fx), bar, "the tree's bar did not move");
    let (doc, saved) = fx.b.editing_doc().expect("the editor's document");
    assert!(
        doc.contains(&b'b') && !saved,
        "the letter is the editor's: {:?}",
        String::from_utf8_lossy(&doc)
    );
    let ctx = fx.drv.ctx.clone();
    fx.b.editing_drop(&ctx);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.tree.is_some(), "the tree is back");
    assert_eq!(tree_bar(&fx), bar, "its bar where it was");
    let said = fx.b.status_line().text;
    assert!(
        said.starts_with(TREE_HINT),
        "nothing of the editor's left: {said}"
    );
}

/// The editor given over the tree waits for the tree's rows as a viewer does: it puts the tree
/// away (12 §6.1), where nothing of it is read on, so a tree put away before its rows came would
/// have none — nor a bar — until the editor left.
#[test]
fn the_editor_given_over_the_tree_waits_for_its_rows() {
    let mut fx = fixture();
    let file = format!("{}/notes.txt", fx.root);
    let state = with_the_tree(&fx, |s| s.editor = Some(editor_on(file)));
    let (_t5, held) = given_no_rows_yet(&mut fx, state);
    assert!(
        fx.b.ed.reading.is_none() && fx.b.editing.is_none(),
        "no editor on its way over a tree without rows"
    );
    assert!(fx.b.tree.is_some(), "the tree is open, not put away");
    drop(held);
    fx.settle();
    assert!(fx.b.editing.is_some(), "the editor is open");
    let bar = put_away_bar(&fx);
    fx.key(Key::Escape);
    assert!(fx.b.editing.is_none() && fx.b.tree.is_some());
    assert_eq!(tree_bar(&fx), bar, "the tree back, its bar where it was");
}

/// Esc in the editor over the tree (nothing unsaved) leaves the editor for where F4 was (12
/// §6.4): the tree is back in that pass, and that Esc does not close it too.
#[test]
fn esc_in_the_editor_over_the_tree_leaves_for_the_tree() {
    let (mut fx, _t5) = editor_over_the_tree();
    let bar = put_away_bar(&fx);
    fx.key(Key::ArrowDown);
    fx.key(Key::Escape);
    assert!(fx.b.editing.is_none(), "Esc left the editor");
    assert!(fx.b.viewer.is_none(), "for the tree, no viewer");
    assert!(fx.b.tree.is_some(), "the tree is open");
    assert_eq!(tree_bar(&fx), bar, "its bar where it was");
    let said = fx.b.status_line().text;
    assert!(
        said.starts_with(TREE_HINT),
        "nothing of the editor's left: {said}"
    );
}

/// F4 in the editor over the tree shows its file in the viewer (12 §6.4), over the tree put back;
/// Esc there leaves the viewer and keeps the tree.
#[test]
fn the_editors_viewer_over_the_tree_leaves_on_esc_and_keeps_it() {
    let (mut fx, _t5) = editor_over_the_tree();
    let bar = put_away_bar(&fx);
    fx.key(Key::F4);
    fx.settle();
    assert!(fx.b.editing.is_none(), "F4 left the editor");
    assert!(fx.b.viewer.is_some(), "for its viewer");
    assert!(fx.b.tree.is_some(), "over the tree put back");
    assert_eq!(tree_bar(&fx), bar);
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none(), "Esc left the viewer");
    assert!(fx.b.tree.is_some(), "the tree is still open");
    assert_eq!(tree_bar(&fx), bar, "its bar where it was");
}

/// The file F4's viewer opens in these tests: no extension, so the opening sniffs its head (an
/// extension decides the kind with no read).
const PLAIN: &str = "plain";

/// F4 in the editor over the tree, its viewer held on its way (the opening's sniff waits at
/// `gate`): the editor gone, the tree put back, nothing over it yet. The tree's bar as it was.
fn f4s_viewer_on_its_way(gate: &Gate) -> (Fx, Tree5, (usize, usize, usize)) {
    let (mut fx, t5) = editor_over_the_tree_on(PLAIN, gated(gate, "read_head"));
    let bar = put_away_bar(&fx);
    fx.key(Key::F4);
    gate.reached_running(&mut fx);
    assert!(fx.b.opening.is_some(), "F4's viewer on its way");
    assert!(fx.b.editing.is_none() && fx.b.viewer.is_none());
    assert!(fx.b.tree.is_some(), "the tree put back");
    assert_eq!(fx.b.status_line().text, format!("opening {PLAIN}…"));
    (fx, t5, bar)
}

/// The opening is still on its way, not stopped.
fn opening_on(fx: &Fx) -> bool {
    (fx.b.opening.as_ref()).is_some_and(|o| !o.cancel.load(Ordering::Relaxed))
}

/// Esc while F4's viewer is on its way over the tree stops the opening, as Esc in the list does
/// (`Browser::stop`): nothing opens, the status row says so, and the tree stays, its bar where it
/// was.
#[test]
fn esc_while_f4s_viewer_opens_over_the_tree_stops_it_and_keeps_the_tree() {
    let gate = Gate::default();
    let (mut fx, _t5, bar) = f4s_viewer_on_its_way(&gate);
    fx.key(Key::Escape);
    assert!(fx.b.tree.is_some(), "Esc kept the tree");
    assert_eq!(tree_bar(&fx), bar, "its bar where it was");
    assert!(!opening_on(&fx), "Esc stopped the opening");
    gate.release();
    fx.drv.until(&mut fx.b, 10, |b| b.opening.is_none());
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.viewer.is_none(), "nothing opened");
    // The last result, said on the status row over the tree's hint (F-tree-status).
    let said = &fx.b.status.text;
    assert!(said.starts_with("cancelled"), "{said}");
    assert!(fx.b.tree.is_some());
    assert_eq!(tree_bar(&fx), bar);
}

/// ↓ while F4's viewer is on its way over the tree moves nothing: the tree's bar stays and the
/// opening goes on — its viewer then over the tree, whose Esc leaves only it.
#[test]
fn an_arrow_while_f4s_viewer_opens_over_the_tree_leaves_the_trees_bar() {
    let gate = Gate::default();
    let (mut fx, _t5, bar) = f4s_viewer_on_its_way(&gate);
    fx.key(Key::ArrowDown);
    assert_eq!(tree_bar(&fx), bar, "↓: the tree's bar did not move");
    assert!(opening_on(&fx), "the opening goes on");
    gate.release();
    fx.settle();
    both_kept(&fx, bar, "the viewer opened");
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none() && fx.b.tree.is_some());
    assert_eq!(tree_bar(&fx), bar);
}

/// Esc stops F4's viewer on its way over the tree (its sniff held at `gate`), and the opening
/// ends: `cancelled; …` is the window's last result, the tree still open and nothing over it.
fn stop_it(fx: &mut Fx, gate: &Gate) {
    fx.key(Key::Escape);
    gate.release();
    fx.drv.until(&mut fx.b, 10, |b| b.opening.is_none());
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.viewer.is_none() && fx.b.tree.is_some());
    let said = &fx.b.status.text;
    assert!(said.starts_with("cancelled"), "{said}");
}

/// Esc stopping an opening over the tree says so on the status row — `cancelled; …` drawn there,
/// not the tree's hint over it.
#[test]
fn esc_stopping_an_opening_over_the_tree_says_so_on_the_status_row() {
    let gate = Gate::default();
    let (mut fx, _t5, _bar) = f4s_viewer_on_its_way(&gate);
    stop_it(&mut fx, &gate);
    let said = fx.b.status_line().text;
    assert!(
        said.starts_with("cancelled"),
        "the result on the row: {said}"
    );
    assert!(on_screen(&fx, &said), "drawn: {said}");
    assert!(!on_screen(&fx, TREE_HINT), "not the tree's hint over it");
}

/// A key in the tree after that result — ↓, which only moves the bar — brings the tree's hint
/// back (its row says what the bar's row is, 05 §6.1).
#[test]
fn an_arrow_in_the_tree_after_a_result_brings_back_its_hint() {
    let gate = Gate::default();
    let (mut fx, _t5, bar) = f4s_viewer_on_its_way(&gate);
    stop_it(&mut fx, &gate);
    let said = fx.b.status_line().text;
    assert!(said.starts_with("cancelled"), "the result first: {said}");
    fx.key(Key::ArrowDown);
    assert_ne!(tree_bar(&fx).1, bar.1, "↓ moved the tree's bar");
    let said = fx.b.status_line().text;
    assert!(said.starts_with(TREE_HINT), "the tree's hint again: {said}");
    assert!(on_screen(&fx, TREE_HINT));
}

/// A single click on a row of the tree after that result — it only moves the bar — brings the
/// tree's hint back too.
#[test]
fn a_click_in_the_tree_after_a_result_brings_back_its_hint() {
    let gate = Gate::default();
    let (mut fx, _t5, bar) = f4s_viewer_on_its_way(&gate);
    stop_it(&mut fx, &gate);
    let said = fx.b.status_line().text;
    assert!(said.starts_with("cancelled"), "the result first: {said}");
    // `beta`'s row in the tree, on the left (the other side may list a `beta` too).
    let beta = (fx.drv.texts_starting_with("beta").into_iter())
        .find(|(r, t)| t == "beta" && r.left() < 500.0)
        .map(|(r, _)| r.center())
        .expect("beta's row in the tree");
    fx.drv.click(&mut fx.b, beta);
    fx.drv.idle(&mut fx.b, 1);
    assert_ne!(tree_bar(&fx).1, bar.1, "the click moved the tree's bar");
    assert!(fx.b.tree.is_some(), "a single click lists nothing");
    let said = fx.b.status_line().text;
    assert!(said.starts_with(TREE_HINT), "the tree's hint again: {said}");
}

/// 05 §6.2's line at the cap.
const CAP: &str = "4 calls not answering; the tree waits for one to return";

/// Waits, without a pass, until `done` — at most 10 s, a ceiling for a hang only.
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// `pool` at 05 §6.2's cap, on the test's own clock: [`MAX_CALLS`] calls that never beat, each
/// blocked until its sender drops, take every slot — so none of the tree's reads is running — and
/// the pool's clock moves past the watchdog (`Pool::advance`), which abandons them. The tree's
/// reads keep the real 2 s. Dropping what this gives lets the calls return: the cap is over.
fn at_the_cap(pool: &Pool) -> Vec<mpsc::Sender<()>> {
    fill_the_cap(pool, MAX_CALLS)
}

/// [`at_the_cap`] beside calls of the tree's already running that no longer beat: `n` calls of
/// the test's own take the slots left, and the watchdog abandons them all.
fn fill_the_cap(pool: &Pool, n: usize) -> Vec<mpsc::Sender<()>> {
    let (started, began) = mpsc::channel::<()>();
    let held: Vec<mpsc::Sender<()>> = (0..n)
        .map(|_| {
            let (tx, rx) = mpsc::channel::<()>();
            let started = started.clone();
            pool.submit(Job {
                prio: 0,
                dropped: Arc::new(|| false),
                work: Box::new(move |_| {
                    let _ = started.send(());
                    let _ = rx.recv();
                    Box::new(|| {}) as Then
                }),
                abandoned: Box::new(|| {}),
            });
            tx
        })
        .collect();
    for _ in 0..n {
        began
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("every slot is the test's");
    }
    pool.advance(pool.timing().watchdog * 2);
    wait_for("the watchdog abandons them", || pool.held().is_some());
    held
}

/// The cap line still shows while it applies — over a result set meanwhile, which does not end
/// what the cap says; the cap over (its calls return), that result is back, as no key of the tree
/// came since.
#[test]
fn the_trees_cap_line_still_shows_over_a_result() {
    let gate = Gate::default();
    let (mut fx, t5, _bar) = f4s_viewer_on_its_way(&gate);
    let held = at_the_cap(t5.pool());
    stop_it(&mut fx, &gate);
    let said = fx.b.status_line();
    assert_eq!(
        (said.text.as_str(), said.error),
        (CAP, true),
        "the cap line"
    );
    assert!(on_screen(&fx, CAP), "drawn");
    drop(held);
    fx.drv.until(&mut fx.b, 10, |b| {
        b.status_line().text.starts_with("cancelled")
    });
}

/// A key of the tree's while the cap line stands over a result leaves that result for the row —
/// a key clears only a result the row showed: it shows once the cap is over, and the key after
/// that brings the tree's hint back.
#[test]
fn a_key_under_the_cap_line_keeps_the_result_for_the_row() {
    let gate = Gate::default();
    let (mut fx, t5, bar) = f4s_viewer_on_its_way(&gate);
    let held = at_the_cap(t5.pool());
    stop_it(&mut fx, &gate);
    assert_eq!(fx.b.status_line().text, CAP);
    fx.key(Key::ArrowDown);
    assert_ne!(tree_bar(&fx).1, bar.1, "↓ moved the tree's bar");
    assert_eq!(fx.b.status_line().text, CAP, "the cap line still");
    drop(held);
    fx.drv.until(&mut fx.b, 10, |b| b.status_line().text != CAP);
    let said = fx.b.status_line().text;
    assert!(said.starts_with("cancelled"), "kept for the row: {said}");
    fx.key(Key::ArrowDown);
    let said = fx.b.status_line().text;
    assert!(said.starts_with(TREE_HINT), "the tree's hint again: {said}");
}

/// The tree opened at the cap, which lets none of its reads start: the status row says why, not
/// `reading the tree of …` (05 §6.2: opening the tree again does not reset the cap); its calls
/// back, the tree reads.
#[test]
fn the_tree_opened_at_the_cap_says_so_on_the_status_row() {
    let mut fx = fixture();
    let root = fx.root.clone();
    let t5 = with_tree(&mut fx, &root);
    let held = at_the_cap(t5.pool());
    fx.key(Key::F10);
    // Its model is made on a thread (`open_tree`): passes until the row says the cap.
    fx.drv.until(&mut fx.b, 10, |b| b.status_line().text == CAP);
    assert!(fx.b.status_line().error, "said as an error");
    let t = fx.b.tree.as_ref().expect("F10 opened the tree");
    assert!(!t.rows_given, "none of its reads started");
    drop(held);
    fx.settle();
    assert!(fx.b.tree.as_ref().is_some_and(|t| t.rows_given), "it read");
}

/// `state` given to a browser not drawn yet while the cap lets none of the tree's reads start:
/// passes until the put-back has opened the tree and its model, made on a thread (`open_tree`),
/// says the cap; then many more than the put-back's later steps take — by then it has gone on
/// past the tree, and its viewer is on its way or up — then until the viewer is up. Dropping
/// what this gives ends the cap.
fn given_at_the_cap(fx: &mut Fx, state: SwitchState) -> (Tree5, Vec<mpsc::Sender<()>>) {
    let t5 = not_drawn_on(fx, local_connect());
    let held = at_the_cap(t5.pool());
    fx.b.give_state(state).expect("the state is this machine's");
    fx.drv
        .until(&mut fx.b, 10, |b| b.tree.as_ref().is_some_and(|t| t.held()));
    fx.drv.idle(&mut fx.b, 20);
    assert!(
        fx.b.opening.is_some() || fx.b.viewer.is_some(),
        "the put-back went on past the tree at the cap"
    );
    fx.drv.until(&mut fx.b, 10, |b| b.viewer.is_some());
    (t5, held)
}

/// A switch's state given while the cap lets none of the tree's reads start — which may never
/// end (05 §6.2) — is not held back for rows that may never come: the viewer is put back over
/// the tree, which says why it has none.
#[test]
fn a_viewer_given_over_the_tree_at_the_cap_is_not_held_back() {
    let mut fx = fixture();
    let state = notes_over_the_tree(&fx);
    let (_t5, held) = given_at_the_cap(&mut fx, state);
    let t = fx.b.tree.as_ref().expect("the tree is open");
    assert!(!t.rows_given, "none of its reads started");
    assert_eq!(t.view.status.as_ref().map(|s| s.text.as_str()), Some(CAP));
    drop(held);
}

/// The cap over under the viewer put back at it: the tree reads under the viewer, its rows never
/// drawn, and the window settles with the viewer still up — under a viewer the tree's rows need
/// only have come (`TreeSide::settled`) — and is not drawn again every 100 ms for the tree (the
/// tree's part of `Browser::working` is `!Browser::tree_settled`).
#[test]
fn the_cap_over_under_a_viewer_lets_the_window_settle_with_it_up() {
    let mut fx = fixture();
    let state = notes_over_the_tree(&fx);
    let (_t5, held) = given_at_the_cap(&mut fx, state);
    drop(held);
    fx.drv
        .until(&mut fx.b, 10, |b| rows_came(b) && viewer_ready(b));
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.tree_settled(), "the tree under the viewer has settled");
    fx.settle();
    assert!(fx.b.viewer.is_some(), "settled with the viewer up");
    assert!(fx.b.tree_settled(), "nothing drawn again for the tree");
}

/// The switch's open folder at `path`.
fn opened(path: String) -> TreeFolder {
    TreeFolder { path, open: true }
}

/// A state that carries the tree's part, given at the cap: the part is not waited for either —
/// its rows may never come — so the viewer is put back over the tree, and the tree's own row
/// says what was not put back: the bar, and the folder no listing brought.
#[test]
fn a_state_with_the_trees_part_given_at_the_cap_is_not_held_back() {
    let mut fx = fixture();
    let alpha = format!("{}/alpha", fx.root);
    let mut state = notes_over_the_tree(&fx);
    state.tree = Some(TreeState {
        bar: Some(alpha.clone()),
        hidden: false,
        at: 0,
        folders: vec![opened(format!("{}/beta", fx.root))],
    });
    let (_t5, held) = given_at_the_cap(&mut fx, state);
    drop(held);
    fx.settle();
    fx.key(Key::Escape);
    assert!(
        fx.b.viewer.is_none() && fx.b.tree.is_some(),
        "back to the tree"
    );
    assert_eq!(
        fx.b.status_line().text,
        format!(
            "the tree's bar was not put back on {alpha}, nor 1 of its folders: the tree could \
             not read then"
        )
    );
}

/// The real disk, the home at the fixture's folder, the listing of `stall` held — beating until
/// [`Stall::quiet`], so the real 2 s never abandon it, then not: a call that no longer answers,
/// which the cap counts once abandoned — until [`Stall::release`] or the tree closes.
struct Stall {
    real: Arc<dyn Disk>,
    home: String,
    stall: String,
    /// The listing still held, and whether it beats.
    held: Mutex<(bool, bool)>,
    moved: std::sync::Condvar,
    reached: AtomicBool,
}

impl Stall {
    fn quiet(&self) {
        self.held.lock().unwrap().1 = false;
    }

    fn release(&self) {
        self.held.lock().unwrap().0 = false;
        self.moved.notify_all();
    }
}

impl Disk for Stall {
    fn list(
        &self,
        path: &str,
        budget: Option<Budget>,
        full: bool,
        guard: &[String],
        live: &Live,
    ) -> std::io::Result<Listing> {
        if path == self.stall {
            self.reached.store(true, Ordering::SeqCst);
            let mut held = self.held.lock().unwrap();
            while held.0 && !(live.stop)() {
                if held.1 {
                    (live.beat)();
                }
                held = (self.moved)
                    .wait_timeout(held, std::time::Duration::from_millis(20))
                    .unwrap()
                    .0;
            }
        }
        self.real.list(path, budget, full, guard, live)
    }

    fn resolve(&self, path: &str) -> std::io::Result<Resolved> {
        self.real.resolve(path)
    }

    fn home(&self) -> std::io::Result<Resolved> {
        self.real.resolve(&self.home)
    }

    fn mounts(&self) -> std::io::Result<Mounts> {
        self.real.mounts()
    }

    fn statvfs(&self, path: &str) -> std::io::Result<FsStat> {
        self.real.statvfs(path)
    }
}

/// What a test's [`Stall`] and pool leave behind, let go when it ends.
struct Unstall(Arc<Stall>, Pool);

impl Drop for Unstall {
    fn drop(&mut self) {
        self.0.release();
        self.1.shutdown();
    }
}

/// A state that carries the tree's part, the cap reached once the tree has rows: what is back
/// stays back — the folders opened, the bar on its row, which is there — and only the rest is
/// given up, the tree's row counting it: `alpha/sub`, which `alpha`'s listing (held, then
/// abandoned) never brought.
#[test]
fn a_part_cut_short_by_the_cap_keeps_what_is_back() {
    let mut fx = fixture();
    let (alpha, beta) = (format!("{}/alpha", fx.root), format!("{}/beta", fx.root));
    std::fs::create_dir(format!("{alpha}/sub")).unwrap();
    let mut state = notes_over_the_tree(&fx);
    state.tree = Some(TreeState {
        bar: Some(alpha.clone()),
        hidden: false,
        at: 0,
        folders: vec![
            opened(beta.clone()),
            opened(alpha.clone()),
            opened(format!("{alpha}/sub")),
        ],
    });
    let _t5 = not_drawn_on(&mut fx, local_connect());
    let disk = Arc::new(Stall {
        real: LocalFs::disk(),
        home: fx.root.clone(),
        stall: alpha.clone(),
        held: Mutex::new((true, true)),
        moved: std::sync::Condvar::new(),
        reached: AtomicBool::new(false),
    });
    let pool = Pool::new(Timing::default());
    let _unstall = Unstall(disk.clone(), pool.clone());
    let (d, p) = (disk.clone(), pool.clone());
    let connect: TreeConnect = Arc::new(move |_: &AtomicBool| {
        Ok((
            LocalFs::tree_with(d.clone() as Arc<dyn Disk>, p.clone()),
            None,
        ))
    });
    fx.b.set_tree_connect(connect, "f-tree-part-cut-short");
    fx.b.give_state(state).expect("the state is this machine's");
    // Passes until `beta` and `alpha` are put back and nothing of the tree's is on its way but
    // `alpha`'s listing.
    let opened_now = |b: &Browser| {
        b.tree.as_ref().is_some_and(|t| {
            matches!(&t.model, super::super::TreeModel::Open(m)
                if m.touched() == [(alpha.clone(), true), (beta.clone(), true)])
        })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !(opened_now(&fx.b)
        && disk.reached.load(Ordering::SeqCst)
        && pool.outstanding() == (1, 0))
    {
        assert!(std::time::Instant::now() < deadline, "the tree read");
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    disk.quiet();
    let held = fill_the_cap(&pool, MAX_CALLS - 1);
    fx.drv.until(&mut fx.b, 10, viewer_ready);
    fx.key(Key::Escape);
    assert!(
        fx.b.viewer.is_none() && fx.b.tree.is_some(),
        "back to the tree"
    );
    let t = fx.b.tree.as_ref().expect("the tree is open");
    assert_eq!(
        t.view.bar_row().map(|r| r.name.as_str()),
        Some("alpha"),
        "the bar put back on its row"
    );
    assert_eq!(
        fx.b.status_line().text,
        "1 of the tree's folders was not put back: the tree could not read then"
    );
    drop(held);
}

/// A key of the tree's in the pass the cap line goes (its calls returned since the last pass
/// drew it) keeps the result under it: the row never showed that result.
#[test]
fn a_key_in_the_pass_the_cap_line_goes_keeps_the_result() {
    let gate = Gate::default();
    let (mut fx, t5, _bar) = f4s_viewer_on_its_way(&gate);
    let held = at_the_cap(t5.pool());
    stop_it(&mut fx, &gate);
    assert_eq!(fx.b.status_line().text, CAP);
    drop(held);
    // The calls back with no pass since: the next pass reads the cap gone, then takes ↓.
    wait_for("the calls return", || t5.pool().held().is_none());
    fx.key(Key::ArrowDown);
    let said = fx.b.status_line().text;
    assert!(said.starts_with("cancelled"), "kept for the row: {said}");
}

/// The tree open on `fx`'s folder (its rows `~`, `alpha`, `beta`, the bar on `~`).
fn the_tree_open(fx: &mut Fx) -> Tree5 {
    let root = fx.root.clone();
    let t5 = with_tree(fx, &root);
    open_tree(fx, Modifiers::NONE);
    t5
}

/// What an F4 launch reports, as `launch` in [`Start`] makes it.
const LAUNCHED: &str = "opened in VS Code";

/// A result that lands in the pass of a key of the tree's (a launch's report, polled first in
/// the pass) stays for the row: the key came before the row showed it. Key repeat makes such a
/// pass likely.
#[test]
fn a_result_landing_in_the_pass_of_a_tree_key_stays_for_the_row() {
    let mut fx = fixture();
    let _t5 = the_tree_open(&mut fx);
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(LAUNCHED.to_string())).unwrap();
    fx.b.launches.push(rx);
    fx.key(Key::ArrowDown);
    assert_eq!(fx.b.status_line().text, LAUNCHED, "kept for the row");
    assert!(on_screen(&fx, LAUNCHED), "drawn");
    fx.key(Key::ArrowDown);
    let said = fx.b.status_line().text;
    assert!(said.starts_with(TREE_HINT), "the tree's hint again: {said}");
}

/// A file operation's line, as `after_operation` sets it at the end of a pass.
const COPIED: &str = "copied 1 item";

/// The line `after_operation` sets: a job that ends after the row was drawn.
fn a_job_ends(fx: &mut Fx) {
    let ctx = fx.drv.ctx.clone();
    fx.b.after_operation(
        &ctx,
        Changed {
            dirs: Vec::new(),
            bar: None,
            said: Some(Status::info(COPIED)),
        },
    );
}

/// A file operation that ends after the row was drawn, then Esc closing the tree: the row never
/// showed its line, so the list's row does.
#[test]
fn a_result_set_after_the_rows_draw_survives_esc_to_the_list() {
    let mut fx = fixture();
    let _t5 = the_tree_open(&mut fx);
    a_job_ends(&mut fx);
    fx.key(Key::Escape);
    assert!(fx.b.tree.is_none(), "Esc closed the tree");
    assert_eq!(fx.b.status_line().text, COPIED, "the list's row says it");
    assert!(on_screen(&fx, COPIED), "drawn");
}

/// The F-key switch's line while it did not take effect (04 §6.3), as its feed puts it where the
/// window's rows read it — `None` takes it away.
fn fkeys_said(fx: &Fx, line: Option<&str>) {
    let id = crate::gui::fkeys_line_id();
    fx.drv.ctx.data_mut(|d| match line {
        Some(line) => {
            d.insert_temp(id, crate::gui::FkeysLine(line.to_string()));
        }
        None => d.remove::<crate::gui::FkeysLine>(id),
    });
}

/// The F-key switch's line is said on the tree's row, as on the list's — over the tree's hint,
/// and over a result, which never covers it (04 §6.3); it gone, the result is back.
#[test]
fn the_f_key_switchs_line_is_said_on_the_trees_row_over_a_result() {
    let mut fx = fixture();
    let _t5 = the_tree_open(&mut fx);
    let line = "F1–F12 are not in effect: refused by a test";
    fkeys_said(&fx, Some(line));
    fx.drv.idle(&mut fx.b, 1);
    let said = fx.b.status_line();
    assert_eq!(
        (said.text.as_str(), said.error),
        (line, true),
        "over the hint"
    );
    assert!(on_screen(&fx, line), "drawn");
    a_job_ends(&mut fx);
    fx.drv.idle(&mut fx.b, 1);
    assert_eq!(fx.b.status_line().text, line, "over the result");
    fkeys_said(&fx, None);
    fx.drv.idle(&mut fx.b, 1);
    assert_eq!(fx.b.status_line().text, COPIED, "the result again");
}

/// What a sender left out of its state, said on the receiver's row (`SwitchState::said`).
const LEFT_OUT: &str = "the git panel of /x: its plan is left out: the line would pass 64 MiB";

/// A switch's state for the tree whose bar is not here, `edit` with it.
fn bar_gone(fx: &Fx, edit: impl FnOnce(&mut SwitchState)) -> (SwitchState, String) {
    let gone = format!("{}/gone", fx.root);
    let state = with_the_tree(fx, |s| {
        s.tree = Some(TreeState {
            bar: Some(gone.clone()),
            hidden: false,
            at: 0,
            folders: Vec::new(),
        });
        edit(s);
    });
    (
        state,
        format!("the tree's bar was on {gone}, which is not here"),
    )
}

/// A switch's state whose tree bar is not here, with another line said: each is said once — the
/// tree's own line first, then, a key of the tree's having taken it, the other line without it.
#[test]
fn a_switchs_tree_bar_not_here_is_said_once() {
    let mut fx = fixture();
    let (state, bar_line) = bar_gone(&fx, |s| s.said = vec![LEFT_OUT.to_string()]);
    let _t5 = given(&mut fx, state);
    assert!(fx.b.tree.is_some(), "the tree is open");
    assert_eq!(fx.b.status_line().text, bar_line, "the tree's own line");
    // A letter: a key that asks the model something (`tree_actions`), which takes it.
    fx.typed("a");
    let said = fx.b.status_line().text;
    assert_eq!(said, LEFT_OUT, "the other line, the bar's not again");
    fx.typed("b");
    let said = fx.b.status_line().text;
    assert!(said.starts_with(TREE_HINT), "the tree's hint: {said}");
}

/// The same state with the editor over the tree: the tree is put away with its line, which is
/// said once the editor leaves for the tree.
#[test]
fn a_switchs_tree_bar_not_here_is_said_after_the_editor() {
    let mut fx = fixture();
    let file = format!("{}/notes.txt", fx.root);
    let (state, bar_line) = bar_gone(&fx, |s| s.editor = Some(editor_on(file)));
    let _t5 = given(&mut fx, state);
    assert!(fx.b.editing.is_some(), "the editor is open");
    fx.key(Key::Escape);
    assert!(
        fx.b.editing.is_none() && fx.b.tree.is_some(),
        "back to the tree"
    );
    assert_eq!(fx.b.status_line().text, bar_line, "said now");
}

/// A result that lands in the pass of a click on the tree — its release, after the row was drawn
/// in that pass — stays for the row: the click came at the last pass's row.
#[test]
fn a_result_landing_in_the_pass_of_a_tree_click_stays_for_the_row() {
    let mut fx = fixture();
    let _t5 = the_tree_open(&mut fx);
    let beta = (fx.drv.texts_starting_with("beta").into_iter())
        .find(|(r, t)| t == "beta" && r.left() < 500.0)
        .map(|(r, _)| r.center())
        .expect("beta's row in the tree");
    fx.drv.move_to(&mut fx.b, beta);
    fx.drv.press(&mut fx.b, egui::PointerButton::Primary);
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(LAUNCHED.to_string())).unwrap();
    fx.b.launches.push(rx);
    fx.drv.release(&mut fx.b, egui::PointerButton::Primary);
    fx.drv.idle(&mut fx.b, 1);
    assert_eq!(tree_bar(&fx).1, 2, "the click put the bar on beta");
    assert_eq!(fx.b.status_line().text, LAUNCHED, "kept for the row");
}

/// The tree open on a remote's folder (posing as `box`) and the editor's whole read of
/// `notes.txt` on its way, held in its connect, as the switch's state gives the editor once the
/// tree is open (10 §7.4, `give_editor`). The tree's bar as it is, and the remote's switches.
fn editors_read_on_its_way() -> (Fx, Tree5, (usize, usize, usize), Arc<super::s7::OddRead>) {
    let (connect, odd) = odd_fs("notes.txt", Odd::Held);
    let mut fx = fixture_with(Some("box"), connect, None);
    let root = fx.root.clone();
    let t5 = with_tree(&mut fx, &root);
    super::s5::open_tree(&mut fx, Modifiers::NONE);
    let bar = tree_bar(&fx);
    odd.armed.store(true, Ordering::Relaxed);
    odd.connects_held.store(true, Ordering::Relaxed);
    let ctx = fx.drv.ctx.clone();
    fx.b.give_editor(&ctx, editor_on(format!("{root}/notes.txt")));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while odd.connect_holds.load(Ordering::Relaxed) == 0 {
        assert!(std::time::Instant::now() < deadline, "the read connects");
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(fx.b.ed.reading.is_some(), "the read on its way");
    assert!(fx.b.tree.is_some() && fx.b.editing.is_none());
    (fx, t5, bar, odd)
}

/// Esc while the editor's read is on its way over the tree stops the read (the editor's own pass
/// takes it first, wherever F4 was pressed: `editing_before`): nothing opens, and the tree stays,
/// its bar where it was.
#[test]
fn esc_while_the_editor_reads_over_the_tree_stops_the_read_and_keeps_the_tree() {
    let (mut fx, _t5, bar, odd) = editors_read_on_its_way();
    fx.key(Key::Escape);
    assert!(fx.b.ed.reading.is_none(), "Esc stopped the read");
    // The last result, said on the status row over the tree's hint (F-tree-status).
    let said = &fx.b.status.text;
    assert!(said.starts_with("cancelled; notes.txt"), "{said}");
    assert_eq!(fx.b.status_line().text, *said);
    assert!(fx.b.tree.is_some(), "Esc kept the tree");
    assert_eq!(tree_bar(&fx), bar, "its bar where it was");
    odd.connects_held.store(false, Ordering::Relaxed);
    fx.drv.idle(&mut fx.b, 3);
    assert!(fx.b.editing.is_none(), "nothing opened");
}

/// ↓ while the editor's read is on its way over the tree moves nothing: the bar stays, the read
/// goes on.
#[test]
fn an_arrow_while_the_editor_reads_over_the_tree_leaves_the_trees_bar() {
    let (mut fx, _t5, bar, odd) = editors_read_on_its_way();
    fx.key(Key::ArrowDown);
    assert_eq!(tree_bar(&fx), bar, "↓: the tree's bar did not move");
    assert!(fx.b.ed.reading.is_some(), "the read goes on");
    odd.connects_held.store(false, Ordering::Relaxed);
}

/// The git panel's route, no switch: Enter on a file row asks for its diff, Tab goes back to the
/// list and F10 opens the tree while the diff is on its way (the list's keys wait for an opening,
/// not for a git read); the diff lands, and its viewer stands over the tree. Esc leaves the viewer
/// and keeps the tree, its bar where it was; the status row is the viewer's meanwhile. The diff is
/// planted on its way as `ask_reveal` keeps it (s2's tests do the same), so it lands when the test
/// says.
#[test]
fn a_git_diff_that_lands_after_f10_stands_over_the_tree_and_esc_leaves_only_it() {
    let Some(git) = fixture::git() else {
        eprintln!("skipped: no git");
        return;
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    g.tab_into_git();
    let file = g.repo.tmp.path().join("late.diff");
    std::fs::write(&file, "+late\n").unwrap();
    let (tx, rx) = mpsc::channel();
    g.panel_mut().reveal = Some(Pending {
        rx,
        handle: Handle::new(),
    });
    g.key(Key::Tab);
    assert!(
        g.b().git_focused().is_none(),
        "the keyboard back in the list"
    );
    let top = g.top();
    let _t5 = with_tree(&mut g.fx, &top);
    g.key(Key::F10);
    g.until("the tree's rows", |b| {
        b.tree.as_ref().is_some_and(|t| t.rows_given)
    });
    tx.send(Revealed::File {
        file,
        title: "late".into(),
        edit: format!("{top}/a.txt"),
    })
    .unwrap();
    g.until("the diff's viewer", |b| b.viewer.is_some());
    g.settle();
    assert!(g.b().tree.is_some(), "the viewer stands over the tree");
    assert!(g.painted("+late"), "the diff shows");
    assert_eq!(g.b().status_line().text, BACK_TO_THE_TREE);
    let bar = tree_bar(&g.fx);
    g.key(Key::ArrowDown);
    both_kept(&g.fx, bar, "↓");
    g.key(Key::Escape);
    assert!(g.b().viewer.is_none(), "Esc left the viewer");
    assert!(g.b().tree.is_some(), "the tree is still open");
    assert_eq!(tree_bar(&g.fx), bar, "its bar where it was");
}

/// The same route, the diff landing before the tree's first rows (its worker held): the viewer
/// stands over a tree never drawn with rows; they come under it, and the window settles with the
/// viewer still up — under a viewer the tree's rows need only have come (`TreeSide::settled`).
#[test]
fn a_git_diff_that_lands_before_the_trees_rows_lets_the_window_settle() {
    let Some(git) = fixture::git() else {
        eprintln!("skipped: no git");
        return;
    };
    let mut g = Gx::new(small(&git));
    g.wait_for_the_panel();
    g.tab_into_git();
    let file = g.repo.tmp.path().join("early.diff");
    std::fs::write(&file, "+early\n").unwrap();
    let (tx, rx) = mpsc::channel();
    g.panel_mut().reveal = Some(Pending {
        rx,
        handle: Handle::new(),
    });
    g.key(Key::Tab);
    let top = g.top();
    let _t5 = with_tree(&mut g.fx, &top);
    let held = no_rows_yet(&mut g.fx);
    g.key(Key::F10);
    held.0.reached_running(&mut g.fx);
    tx.send(Revealed::File {
        file,
        title: "early".into(),
        edit: format!("{top}/a.txt"),
    })
    .unwrap();
    g.until("the diff's viewer", |b| b.viewer.is_some());
    assert!(
        (g.b().tree.as_ref()).is_some_and(|t| !t.rows_given),
        "over a tree without rows"
    );
    drop(held);
    g.until("the tree's rows, unseen, and the viewer ready", |b| {
        rows_came(b) && viewer_ready(b)
    });
    g.idle(2);
    assert!(
        g.b().tree_settled(),
        "the tree under the viewer has settled"
    );
    g.settle();
    assert!(g.b().viewer.is_some(), "settled with the viewer up");
    assert!(g.painted("+early"), "the diff shows");
    // The tree's part of `Browser::working`: nothing drawn again every 100 ms for it.
    assert!(g.b().tree_settled(), "nothing drawn again for the tree");
}
