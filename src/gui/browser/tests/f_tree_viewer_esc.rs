//! F-tree-viewer-esc's tests: a viewer over the directory tree has the keys (04 §3 rule 4: a key
//! acts in the contexts its row names) — Esc leaves the viewer, and the tree is still open with its
//! bar where it was, ready for its own keys again; an arrow, a letter, Enter, F10 and F1 are the
//! viewer's, never the tree's underneath, and the status row is the viewer's. A viewer stands over
//! the tree when a switch's state carries both (10 §7.4: the tree, then the viewer, opened on the
//! receiving side), when the editor over the tree shows its file (F4, 12 §6.4), which puts the tree
//! back first, or when a git panel's diff asked for before F10 lands after it. The editor over the
//! tree holds the tree put away (12 §6.1): none of its keys reach the tree either, and its Esc
//! leaves it for the tree. While a viewer or the editor is still on its way over the tree (F4's
//! opening, the editor's whole read) the tree takes no key either, as the list takes none
//! (`Browser::run`): Esc stops what is on its way, and the tree stays.
//!
//! One thing of the tree's still acts under a viewer, on purpose: an Enter on a link row whose
//! target resolves once a viewer is up lists that target and closes the tree (`tree_pass`). It is
//! reachable — a git diff that lands after F10 and after that Enter — and carried out because it
//! is the owner's own Enter, not a key the viewer was given.

use super::s2::{small, Gx};
use super::s5::{with_tree, Tree5};
use super::s7::{odd_fs, Odd};
use super::*;
use crate::git::history::fixture;
use crate::gui::browser::switch_state::{EditorFocus, EditorState, SwitchState, ViewerState};

/// The status row's words, anywhere on screen.
fn on_screen(fx: &Fx, words: &str) -> bool {
    fx.drv.texts().iter().any(|(_, _, t)| t.contains(words))
}

/// The tree's own status-row hint (05 §1), as it starts.
const TREE_HINT: &str = "Enter list it · → open · ← close";

/// The viewer's status-row hint over the tree: Esc and F3 go back to the tree.
const BACK_TO_THE_TREE: &str = "Esc or F3 back to the tree · F4 VS Code / Zed";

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
    let t5 = with_tree(fx, &root);
    fx.b.give_state(state).expect("the state is this machine's");
    fx.settle();
    t5
}

/// The tree open on the left and `notes.txt`'s viewer over it, as a switch's state gives both.
fn viewer_over_the_tree() -> (Fx, Tree5) {
    let mut fx = fixture();
    let file = format!("{}/notes.txt", fx.root);
    let state = with_the_tree(&fx, |s| {
        s.viewer = Some(ViewerState {
            file,
            view: 1,
            place: None,
            encoding: None,
            wrap: None,
            revision: false,
        })
    });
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

/// The switch's state of xtools's editor on `file`, the caret at its start.
fn editor_on(file: String) -> EditorState {
    EditorState {
        file,
        encoding: None,
        guessed: false,
        caret: 0,
        anchor: None,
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
    // The last result, which the tree's own status row stands over while it is open.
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
    // The last result, which the tree's own status row stands over while it is open.
    let said = &fx.b.status.text;
    assert!(said.starts_with("cancelled; notes.txt"), "{said}");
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
