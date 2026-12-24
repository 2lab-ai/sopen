//! 19 §3 on the lists: what they show while the host does not answer, and that they come back by
//! themselves where they were. The link's world is the test's ([`Script`]), its turns are run by
//! hand, and the host's files are this machine's.

use super::*;
use crate::remote::link::tests::{run, Host, Script};
use crate::remote::link::{Link, Worker};

/// The browser on the tree and 80 files more on host `box`, in dual mode (no preview connects),
/// its left side scrolled to `row30` with the bar on `row45` and `row40` to `row49` selected, its
/// right side in `alpha`; and how often anything connected but the link.
struct Linked {
    fx: Fx,
    script: Script,
    worker: Worker<Script>,
    connects: Arc<AtomicU64>,
}

const NO_CONNECTION: &str = "box: no connection, trying again";

fn linked() -> Linked {
    let connects: Arc<AtomicU64> = Arc::default();
    let count = connects.clone();
    let connect: Connect = Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>)
    });
    let mut fx = fixture_with(Some("box"), connect, None);
    for n in 0..80 {
        std::fs::write(format!("{}/row{n:02}", fx.root), "x\n").unwrap();
    }
    fx.b.mode = view::Mode::Dual;
    let (root, alpha) = (fx.root.clone(), format!("{}/alpha", fx.root));
    fx.b.list(Some(0), root, Some("row45".into()), None);
    fx.b.list(Some(1), alpha, Some("inner.txt".into()), None);
    fx.settle();
    fx.b.panels[0].select_group("row4*", true);
    let row30 = fx.names(0).iter().position(|n| n == "row30").unwrap();
    fx.b.panels[0].top = row30;
    fx.drv.idle(&mut fx.b, 1);
    let script = Script::new();
    let (link, worker) = Link::stepped(script.clone());
    fx.b.set_link(link);
    connects.store(0, Ordering::SeqCst);
    Linked {
        fx,
        script,
        worker,
        connects,
    }
}

impl Linked {
    /// The host is gone, and the link has seen it; the window has not yet.
    fn cut(&mut self) {
        self.script.cut();
        self.script.told().master = None;
        self.worker.turn();
    }

    /// The host answers again, and the link is up.
    fn back(&mut self) {
        self.script.told().host = Host::Answers;
        run(&self.script, &mut self.worker, 60);
    }

    /// [`Linked::back`], and the window has caught up.
    fn back_on_screen(&mut self) {
        self.back();
        self.fx.drv.idle(&mut self.fx.b, 1);
        self.fx.settle();
    }

    fn status(&mut self) -> (String, bool) {
        self.fx.drv.idle(&mut self.fx.b, 1);
        let said = self.fx.b.status_line();
        (said.text, said.error)
    }

    /// The left side's bar, first row and selection, by name.
    fn place(&self) -> (String, String, Vec<String>) {
        let panel = &self.fx.b.panels[0];
        let top = panel.entries[panel.top].name.clone();
        let selected = panel.selection().iter().map(|e| e.name.clone()).collect();
        (panel.current().unwrap().name.clone(), top, selected)
    }
}

/// While the host does not answer the rows, the bar and the selection stay, the status row says so
/// in its plain colour, and a key that needs the host says the same at once and waits for
/// nothing; the others go on. Once it answers both sides are read again, no key pressed, over the
/// link's own session: the bar, the first row and the selection by name, what changed meanwhile
/// among the rows.
#[test]
fn nc_the_lists_come_back_by_themselves_where_they_were() {
    let mut l = linked();
    let (before, rows) = (l.place(), l.fx.names(0));
    assert_eq!((before.0.as_str(), before.1.as_str()), ("row45", "row30"));
    l.cut();
    assert_eq!(l.status(), (NO_CONNECTION.to_string(), false));
    assert_eq!((l.place(), l.fx.names(0)), (before.clone(), rows));
    std::fs::write(format!("{}/another", l.fx.root), "new\n").unwrap();
    std::fs::write(format!("{}/alpha/another", l.fx.root), "new\n").unwrap();
    std::fs::remove_file(format!("{}/row41", l.fx.root)).unwrap();
    for key in [Key::Enter, Key::Backspace, Key::F3, Key::F5, Key::F8] {
        l.fx.key(key);
        assert!(l.fx.b.listing.is_empty() && l.fx.b.opening.is_none());
        assert!(!l.fx.b.ops.holds_keyboard(), "{key:?} asks nothing");
        assert_eq!(l.status(), (NO_CONNECTION.to_string(), false), "{key:?}");
    }
    l.fx.key(Key::ArrowDown);
    assert_eq!(l.place().0, "row46", "the bar moves");
    l.fx.key(Key::ArrowUp);
    l.back_on_screen();
    let (bar, top, selected) = l.place();
    assert_eq!((bar, top), (before.0, before.1));
    let kept: Vec<_> = (before.2.into_iter()).filter(|n| n != "row41").collect();
    assert_eq!(selected, kept);
    assert!(l.fx.names(0).contains(&"another".to_string()));
    assert_eq!(l.fx.names(1), ["..", "another", "inner.txt"]);
    assert_eq!(l.fx.b.panels[1].current().unwrap().name, "inner.txt");
    assert!(!l.status().0.contains("no connection"));
    assert_eq!(l.connects.load(Ordering::SeqCst), 0, "the link's session");
}

/// A name the bar was on that is gone leaves the bar at its row's number; a hidden window, which
/// ran no pass while the link was down and came back, catches up in its next.
#[test]
fn nc_a_hidden_window_catches_up_and_a_gone_name_leaves_the_bar_in_its_row() {
    let mut l = linked();
    let row = l.fx.b.panels[0].highlight;
    l.cut();
    std::fs::remove_file(format!("{}/row45", l.fx.root)).unwrap();
    l.back();
    assert_eq!(l.fx.b.panels[0].highlight, row, "no pass yet");
    l.fx.drv.idle(&mut l.fx.b, 1);
    l.fx.settle();
    assert_eq!(
        (l.fx.b.panels[0].highlight, l.place().0),
        (row, "row46".into())
    );
    assert_eq!(l.place().1, "row30");
    // Back and gone again without a pass: down, nothing listed over what came between.
    l.cut();
    l.back();
    l.cut();
    std::fs::write(format!("{}/another", l.fx.root), "new\n").unwrap();
    assert_eq!(l.status(), (NO_CONNECTION.to_string(), false));
    assert!(l.fx.b.listing.is_empty());
    l.back_on_screen();
    assert!(l.fx.names(0).contains(&"another".to_string()));
}

/// A listing under way when the link goes down is given up: the keys are free at once, its worker
/// still holding the old session and its lock; what it brings at last is read by nobody, and the
/// lists did not wait for it.
#[test]
fn nc_a_listing_under_way_is_given_up() {
    let mut l = linked();
    let gate = Gate::default();
    let held = gated(&gate, "list_entries")().unwrap();
    *l.fx.b.conn.lock().unwrap() = held;
    l.fx.key(Key::Backspace);
    gate.reached();
    assert_eq!(l.fx.b.listing.len(), 1);
    l.cut();
    assert_eq!(l.status(), (NO_CONNECTION.to_string(), false));
    assert!(l.fx.b.listing.is_empty(), "given up");
    l.fx.key(Key::ArrowDown);
    assert_eq!(l.place().0, "row46", "the keys are free");
    l.back_on_screen();
    let root = l.fx.root.clone();
    assert_eq!(l.fx.b.panels[0].dir, root, "listed with the old lock held");
    gate.release();
    l.fx.drv.idle(&mut l.fx.b, 5);
    assert_eq!(
        (l.fx.b.panels[0].dir.clone(), l.place().0),
        (root, "row46".into())
    );
}

/// The lists' own session lost over a master that lives: the link's look brings another, whoever
/// noticed. What lists by itself never connects by itself, so it cannot ask; a key does, where
/// the host needs a login, as it always did.
#[test]
fn nc_only_a_key_that_lists_connects() {
    let mut l = linked();
    let root = l.fx.root.clone();
    let by_itself = |l: &mut Linked| {
        l.fx.b
            .relist(Some(0), root.clone(), None, None, By::Itself, None);
        l.fx.settle();
    };
    l.fx.b.session_died();
    by_itself(&mut l);
    assert_eq!(l.connects.load(Ordering::SeqCst), 0);
    assert!(l.fx.b.list_errors[0].is_some());
    l.worker.turn();
    l.fx.drv.idle(&mut l.fx.b, 1);
    l.fx.settle();
    assert_eq!(l.fx.b.list_errors, [None, None], "over the link's session");
    l.script.told().host = Host::Asks;
    l.script.told().master = None;
    l.worker.turn();
    let (row, error) = l.status();
    assert!(row.starts_with("box: ssh cannot ask here"), "{row}");
    assert!(error, "the person has to act");
    by_itself(&mut l);
    assert_eq!(l.connects.load(Ordering::SeqCst), 0, "by itself");
    let modifiers = Modifiers::COMMAND;
    l.fx.drv.key(&mut l.fx.b, Key::R, modifiers);
    l.fx.settle();
    assert_eq!(l.connects.load(Ordering::SeqCst), 1, "a key");
    assert_eq!(l.fx.b.list_errors, [None, None]);
}

/// A folder that answers nothing though the host does — on a mount of its own that hangs: the link
/// brings one session for it, then leaves it, said on the status row; never one after another.
#[test]
fn nc_a_folder_that_hangs_takes_one_session() {
    let mut l = linked();
    let session = || Box::new(super::f_window_refusal::Dead) as Box<dyn RemoteFs + Send>;
    l.script.told().session = Box::new(session);
    l.fx.b.session_died();
    let root = l.fx.root.clone();
    l.fx.b.relist(Some(0), root, None, None, By::Itself, None);
    l.fx.settle();
    for _ in 0..10 {
        run(&l.script, &mut l.worker, 10);
        l.fx.drv.idle(&mut l.fx.b, 1);
        l.fx.settle();
    }
    let runs = l.script.told().runs.clone();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(l.status().1, "said: {:?}", l.status());
}

/// This machine's files have no link, nor has a run of a `sopen B` session (16 §6).
#[test]
fn nc_whose_link_is_kept() {
    let host = |label, from_origin| {
        let spec = crate::gui::browser::link::linked(label, from_origin);
        spec.map(|spec| spec.destination())
    };
    assert_eq!(host(None, false), None);
    assert_eq!(host(Some("me@box"), true), None);
    assert_eq!(host(Some("me@box"), false).as_deref(), Some("me@box"));
}
