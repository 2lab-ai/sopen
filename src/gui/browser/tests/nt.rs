//! 19 §3 on the directory tree: what it shows while the host does not answer, and that it comes
//! back by itself where it was. The tree reads over sessions to this machine's `sftp-server`
//! that the test cuts, silences or holds ([`Hosted`]); the link's world is the test's
//! ([`Script`]) and its turns are run by hand.

use super::*;
use crate::gui::testkit::HANG;
use crate::remote::link::tests::{run, Host, Script};
use crate::remote::link::{Link, Worker};
use crate::remote::Hosted;
use std::os::unix::fs::PermissionsExt as _;

const NO_CONNECTION: &str = "box: no connection, trying again";

/// The browser on host `box`, its folder the account's home: 90 folders `d00`…`d89`, `s0` to
/// `s4` in each — too many to open by themselves (05 §5) — and 1000 bytes in each of those.
struct Net {
    fx: Fx,
    host: Hosted,
    script: Script,
    worker: Worker<Script>,
}

impl Drop for Net {
    fn drop(&mut self) {
        SHUT.iter().for_each(|dir| give_back(&self.put(dir)));
    }
}

/// The folders a test may make unreadable.
const SHUT: [&str; 2] = ["d22", "d25"];

fn shut(dir: &str) {
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o000)).unwrap();
}

/// The folder `dir`, made unreadable, is given back.
fn give_back(dir: &str) {
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
}

fn net() -> Option<Net> {
    // A cache of the test's own: it keeps homes and sizes by the host's name.
    static N: AtomicU64 = AtomicU64::new(0);
    let name = format!("nt-{}", N.fetch_add(1, Ordering::Relaxed));
    let mut fx = fixture_with(Some("box"), local_connect(), None);
    for (n, s) in (0..90).flat_map(|n| (0..5).map(move |s| (n, s))) {
        let dir = format!("{}/d{n:02}/s{s}", fx.root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/kb"), [0; 1000]).unwrap();
    }
    let host = Hosted::new(&fx.root);
    if !host.there() {
        return None;
    }
    let theirs = host.clone();
    let connect: TreeConnect = Arc::new(move |_: &AtomicBool| Ok((theirs.tree()?, None)));
    fx.b.set_tree_connect(connect, &name);
    fx.b.mode = view::Mode::Dual;
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    let script = Script::new();
    let (link, worker) = Link::stepped(script.clone());
    fx.b.set_link(link);
    fx.drv.idle(&mut fx.b, 1);
    Some(Net {
        fx,
        host,
        script,
        worker,
    })
}

impl Net {
    /// The host is gone, its connections with it or — `silent` — hanging, and the window has seen
    /// what the link says.
    fn down(&mut self, silent: bool) {
        match silent {
            true => self.host.silence(),
            false => self.host.cut(),
        }
        self.script.cut();
        self.script.told().master = None;
        self.worker.turn();
        self.fx.drv.idle(&mut self.fx.b, 1);
        // An operation's own line comes first.
        assert!(self.status() == NO_CONNECTION || self.fx.b.ops.busy());
    }

    /// The host answers, and the link is up; the window has not seen it.
    fn up(&mut self) {
        self.host.refuse(None);
        self.script.told().host = Host::Answers;
        run(&self.script, &mut self.worker, 60);
    }

    fn status(&self) -> String {
        self.fx.b.status_line().text
    }

    /// F10, and the tree has read what it reads by itself.
    fn f10(&mut self) {
        self.fx.key(Key::F10);
        self.quiet();
    }

    fn model(&self) -> &crate::tree::Tree {
        match self.fx.b.tree.as_ref().map(|t| &t.model) {
            Some(TreeModel::Open(model)) => model,
            _ => panic!("the tree is not open: {:?}", self.status()),
        }
    }

    /// Passes until nothing the tree asked is on its way.
    #[track_caller]
    fn quiet(&mut self) {
        // What the link says is heard on a pass.
        self.fx.drv.idle(&mut self.fx.b, 1);
        self.until("a tree at rest", |fx| {
            let tree = fx.b.tree.as_ref();
            tree.is_some_and(|t| match &t.model {
                TreeModel::Open(model) => model.built() && t.told.is_some() && !model.in_flight(),
                _ => false,
            })
        });
        self.fx.drv.idle(&mut self.fx.b, 2);
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Fx) -> bool) {
        let began = std::time::Instant::now();
        while !done(&self.fx) {
            let late = began.elapsed() > HANG;
            assert!(!late, "{what}: {:?} {:?}", self.status(), self.rows());
            self.fx.drv.idle(&mut self.fx.b, 1);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The rows, each two cells deeper a level, an unreadable one marked.
    fn rows(&self) -> Vec<String> {
        let rows = self.fx.b.tree.iter().flat_map(|t| &t.view.rows);
        let marked = |r: &tree::TreeRow| match r.info.size {
            tree::Size::Tag(tree::Tag::Unreadable) => " ?",
            _ => "",
        };
        rows.map(|r| format!("{}{}{}", "  ".repeat(r.depth), r.name, marked(r)))
            .collect()
    }

    /// The bar's row and the first on screen, by name.
    fn place(&self) -> (String, String) {
        let view = &self.fx.b.tree.as_ref().unwrap().view;
        let name = |at: usize| view.rows[at].name.clone();
        (name(view.bar), name(view.top))
    }

    /// The bar on the folder `path` of the home.
    fn bar_on(&mut self, path: &str) {
        let path = format!("{}/{path}", self.fx.root);
        let row = self.model().rows().into_iter().find(|r| r.path == path);
        let id = row.unwrap_or_else(|| panic!("no row {path}")).id;
        let t = self.fx.b.tree.as_mut().unwrap();
        t.view.put_bar(tree::view_id(id));
        self.fx.drv.idle(&mut self.fx.b, 1);
    }

    /// → on the folder `path`.
    fn open(&mut self, path: &str) {
        self.bar_on(path);
        self.fx.key(Key::ArrowRight);
    }

    fn put(&self, path: &str) -> String {
        format!("{}/{path}", self.fx.root)
    }

    /// The size a row shows, as its line says it.
    fn size(&self, name: &str) -> String {
        let t = self.fx.b.tree.as_ref().unwrap();
        let row = t.view.rows.iter().find(|r| r.name == name).unwrap();
        match row.info.size {
            tree::Size::Bytes { n, more, cached } => tree::size_text(n, more, cached),
            size => format!("{size:?}"),
        }
    }
}

/// The tree with three folders open, scrolled, its bar deep inside, the loss of each kind: the
/// rows stay, none of them unreadable, and nothing connects; the host back, without a key the
/// open folders are listed again over one connection — what was made, removed or made unreadable
/// meanwhile is there, is gone, says so — with the bar on its row and the same first row.
#[test]
fn nt_the_tree_comes_back_where_it_was() {
    for silent in [false, true] {
        let Some(mut n) = net() else { return };
        // Never listed, this one.
        shut(&n.put("d22"));
        n.f10();
        for dir in ["d20", "d25", "d30", "d30/s1"] {
            n.open(dir);
        }
        n.quiet();
        n.fx.b.tree.as_mut().unwrap().view.top = 28;
        n.fx.drv.idle(&mut n.fx.b, 1);
        n.quiet();
        let (before, rows) = (n.place(), n.rows());
        assert_eq!(before.0, "s1");
        assert_ne!(before.1, "~", "scrolled");
        assert_eq!(n.host.asked(), 1);
        n.down(silent);
        n.fx.drv.idle(&mut n.fx.b, 5);
        assert_eq!((n.place(), n.rows()), (before.clone(), rows.clone()));
        std::fs::create_dir(n.put("a-new")).unwrap();
        // More between the first row and the bar than goes from there.
        std::fs::create_dir(n.put("d27-new")).unwrap();
        std::fs::create_dir(n.put("d29-new")).unwrap();
        std::fs::create_dir(n.put("d30/s1/in-it")).unwrap();
        std::fs::remove_dir_all(n.put("d20/s0")).unwrap();
        std::fs::remove_dir_all(n.put("d28")).unwrap();
        shut(&n.put("d25"));
        assert_eq!(n.host.asked(), 1, "nothing connects");
        n.up();
        n.quiet();
        let mut now = rows;
        now.retain(|r| r != "  d28");
        let at = |now: &[String], row: &str| now.iter().position(|r| r == row).unwrap();
        now.remove(at(&now, "  d20") + 1);
        now.insert(at(&now, "  d29"), "  d27-new".into());
        now.insert(at(&now, "  d30"), "  d29-new".into());
        now.insert(at(&now, "  d30") + 3, "      in-it".into());
        now.insert(at(&now, "  d00") - 2, "  a-new".into());
        let row = at(&now, "  d25");
        now[row] += " ?";
        assert!(now.contains(&"  d22 ?".to_string()));
        assert_eq!(n.rows(), now, "silent: {silent}");
        assert_eq!(n.place(), before, "silent: {silent}");
        assert_eq!(n.host.asked(), 2, "one connection");
        assert!(!n.status().contains("no connection"));
        assert!(!n.model().again());

        // Readable again after another loss, both are listed: the second return is one too.
        n.down(silent);
        SHUT.iter().for_each(|dir| give_back(&n.put(dir)));
        n.up();
        n.until("readable", |fx| {
            let rows = &fx.b.tree.as_ref().unwrap().view.rows;
            let unreadable =
                |r: &tree::TreeRow| r.info.size == tree::Size::Tag(tree::Tag::Unreadable);
            !rows.iter().any(unreadable)
        });
        n.quiet();
        assert_eq!((n.place(), n.host.asked()), (before, 3));
    }
}

/// A folder being listed and one being sized as the loss comes: neither is unreadable or whole
/// meanwhile, and both come without a key. What a key asks then is not done, waits for nothing
/// and has the link try at once; a key that needs no host acts.
#[test]
fn nt_a_listing_and_a_scan_under_way_go_on() {
    for silent in [false, true] {
        let Some(mut n) = net() else { return };
        n.f10();
        n.open("d03");
        n.quiet();
        n.host.silence();
        n.open("d05");
        n.bar_on("d07");
        n.fx.key(Key::Space);
        let asked = |n: &Net| n.model().owner_busy() && n.model().in_flight();
        assert!(asked(&n));
        n.down(silent);
        n.fx.drv.idle(&mut n.fx.b, 5);
        assert!(asked(&n), "kept, not failed");
        assert!(!n.rows().iter().any(|r| r.ends_with('?')), "{:?}", n.rows());
        let rows = n.rows();
        let size = n.size("d09");
        // (The last row was never listed: it is far below the screen.)
        for (dir, key) in [
            ("d89", Key::ArrowRight),
            ("d09", Key::Space),
            ("d09", Key::Enter),
        ] {
            n.bar_on(dir);
            while n.script.told().runs.pop().is_some() {}
            n.fx.key(key);
            n.worker.turn();
            assert!(!n.script.told().runs.is_empty(), "{key:?} tries the link");
            assert_eq!(n.status(), NO_CONNECTION, "{key:?}");
            assert_eq!((n.rows(), n.size("d09")), (rows.clone(), size.clone()));
        }
        n.bar_on("d09");
        n.fx.drv.key(&mut n.fx.b, Key::R, Modifiers::COMMAND);
        assert_eq!(n.size("d09"), size, "Cmd/Ctrl+R");
        n.bar_on("d03");
        n.fx.key(Key::ArrowLeft);
        assert_eq!(n.rows().len(), rows.len() - 5, "← closes a folder");
        n.up();
        n.quiet();
        assert_eq!((n.size("d07").as_str(), n.host.asked()), ("5.0K", 2));
        assert!(n.rows().contains(&"    s4".to_string()), "listed");
    }
}

/// F10 whose connection is still being made as the link is lost, and one that could not be made
/// before the link knew: the tree waits, saying that the host does not answer, and is there once
/// it is back. A connection that comes after all is closed.
#[test]
fn nt_a_tree_still_connecting_comes_once_the_host_is_back() {
    for refused in [false, true] {
        let Some(mut n) = net() else { return };
        let host = n.host.clone();
        host.gate(!refused);
        host.refuse(refused.then_some("cannot start sftp on box: Connection closed"));
        n.fx.key(Key::F10);
        n.until("connecting", |_| host.asked() == 1);
        if refused {
            n.until("refused", |fx| {
                let tree = fx.b.tree.as_ref().expect("it stays");
                matches!(tree.model, TreeModel::Cut)
            });
        }
        n.down(false);
        n.fx.drv.idle(&mut n.fx.b, 5);
        assert!(n.fx.b.tree.is_some());
        assert_eq!(host.asked(), 1, "nothing connects");
        n.up();
        n.until("asked again", |_| host.asked() == 2);
        host.gate(false);
        n.quiet();
        assert!(n.rows().contains(&"  d00".to_string()), "{:?}", n.rows());
        n.until("one session", |_| host.live() == 1);
        assert_eq!(host.asked(), 2);
    }
}

/// The host there, but no connection for the tree: made once more when the link has looked; that
/// one refused as well, the tree says why and closes, as ever.
#[test]
fn nt_a_tree_that_cannot_connect_tries_once_more() {
    let Some(mut n) = net() else { return };
    let host = n.host.clone();
    host.refuse(Some("cannot start sftp on box: Connection closed"));
    n.fx.key(Key::F10);
    n.until("asked", |_| host.asked() == 1);
    for _ in 0..3 {
        n.script.told().reports += 1;
        n.worker.turn();
        n.fx.drv.idle(&mut n.fx.b, 20);
        std::thread::sleep(Duration::from_millis(50));
    }
    n.until("closed", |fx| fx.b.tree.is_none());
    assert_eq!(host.asked(), 2);
    let said = n.status();
    assert!(
        said.starts_with("the tree cannot open: cannot start sftp"),
        "{said}"
    );
    // A server that refuses one session more answered: at once, in words that help.
    host.refuse(Some("Session open refused by peer"));
    n.fx.key(Key::F10);
    n.until("closed", |fx| fx.b.tree.is_none());
    assert_eq!(host.asked(), 3);
    assert!(
        n.status().contains(crate::stream::SESSION_REFUSED),
        "{}",
        n.status()
    );
}

/// The lists' session gone alone, on a server that has no room for one more: the link comes up over
/// another master, the tree's own session lives, and so does the tree.
#[test]
fn nt_a_living_tree_outlives_a_refused_session() {
    let Some(mut n) = net() else { return };
    n.f10();
    n.open("d20");
    n.quiet();
    let rows = n.rows();
    let raised = |n: &Net| n.fx.b.host_watch().unwrap().seen().0;
    let was = raised(&n);
    n.host.refuse(Some("Session open refused by peer"));
    n.script.told().master = Some((77, false));
    n.worker.turn();
    assert_eq!(raised(&n), was + 1);
    std::fs::create_dir(n.put("d20/s9")).unwrap();
    n.quiet();
    assert_eq!(n.host.asked(), 2, "refused once");
    let mut now = rows;
    let at = now.iter().position(|r| r == "  d21").unwrap();
    now.insert(at, "    s9".into());
    assert_eq!(n.rows(), now, "listed again, none unreadable");
}

/// The tree closed while the host is away stays closed, and one closed while its worker connects
/// again leaves no session. F10 while the host is away opens none; it says so.
#[test]
fn nt_a_tree_closed_while_down_or_during_a_retry_stays_closed() {
    let Some(mut n) = net() else { return };
    let host = n.host.clone();
    n.f10();
    n.down(true);
    n.fx.key(Key::Escape);
    assert!(n.fx.b.tree.is_none());
    n.fx.key(Key::F10);
    assert!(n.fx.b.tree.is_none());
    assert_eq!(n.status(), NO_CONNECTION);
    n.up();
    n.fx.settle();
    assert!(n.fx.b.tree.is_none());
    n.until("no session", |_| host.live() == 0);
    assert_eq!(host.asked(), 1);

    n.f10();
    n.down(true);
    host.gate(true);
    n.up();
    n.until("connecting again", |_| host.asked() == 3);
    n.fx.key(Key::Escape);
    assert!(n.fx.b.tree.is_none());
    host.gate(false);
    n.until("no session", |_| host.live() == 0);
}

/// The tree's connection lost alone, the host there: over another once the link has looked, its
/// rows and places as they were, and nothing listed that had been.
#[test]
fn nt_a_connection_lost_alone_is_made_again_once() {
    let Some(mut n) = net() else { return };
    n.f10();
    n.open("d03");
    n.quiet();
    let (place, rows) = (n.place(), n.rows());
    n.host.end_sessions();
    n.open("d05");
    n.fx.drv.idle(&mut n.fx.b, 5);
    assert_eq!(n.host.asked(), 1);
    n.script.told().reports += 1;
    n.worker.turn();
    n.quiet();
    assert_eq!(n.host.asked(), 2);
    let mut opened = rows;
    let at = opened.iter().position(|r| r == "  d05").unwrap();
    opened.splice(at + 1..at + 1, (0..5).map(|s| format!("    s{s}")));
    assert_eq!((n.rows(), n.place().1), (opened, place.1));
    // An hour later nothing has been asked.
    run(&n.script, &mut n.worker, 3600);
    n.fx.drv.idle(&mut n.fx.b, 5);
    assert_eq!(n.host.asked(), 2);
}

/// Enter on a link whose target does not come: the loss ends the wait, and the tree stays; what a
/// refusal of the lists' own session left on its row goes once the host is back.
#[test]
fn nt_a_links_target_is_given_up_with_the_host() {
    let Some(mut n) = net() else { return };
    std::os::unix::fs::symlink("d03", n.put("c-link")).unwrap();
    n.f10();
    n.bar_on("c-link");
    let gate = Gate::default();
    *n.fx.b.conn.lock().unwrap() = gated(&gate, "realpath")().unwrap();
    n.fx.key(Key::Enter);
    gate.reached();
    n.down(false);
    assert!(n.fx.b.tree.as_ref().unwrap().target.is_none());
    gate.release();
    n.fx.drv.idle(&mut n.fx.b, 5);
    assert_eq!(n.status(), NO_CONNECTION);
    n.fx.key(Key::Enter);
    assert!(
        n.fx.b.tree.as_ref().unwrap().target.is_none(),
        "it needs the host"
    );
    n.up();
    n.quiet();
    n.fx.b.session_died();
    n.fx.key(Key::Enter);
    n.until("said", |fx| {
        fx.b.status_line().text.contains("cannot be reached")
    });
    n.worker.turn();
    n.quiet();
    assert!(!n.status().contains("cannot be reached"), "{}", n.status());
    n.fx.key(Key::Enter);
    n.until("listed", |fx| fx.b.tree.is_none());
    n.fx.settle();
    assert!(
        n.fx.b.panels[0].dir.ends_with("/d03"),
        "{}",
        n.fx.b.panels[0].dir
    );
}

/// A file operation begun before F10 ends as the loss leaves it, its outcome said, and is never
/// run again; the tree beside it comes back.
#[test]
fn nt_a_file_operation_beside_the_tree_is_not_repeated() {
    let Some(mut n) = net() else { return };
    let runs = Arc::<AtomicU64>::default();
    let count = runs.clone();
    let (tx, rx) = mpsc::channel::<()>();
    let rx = Mutex::new(rx);
    n.fx.b.set_ops_connect(Arc::new(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        let _ = rx.lock().unwrap().recv();
        Err(crate::remote::link_lost("cannot start sftp on box"))
    }));
    let alpha = n.put("alpha");
    n.fx.b.list(Some(1), alpha, None, None);
    n.fx.settle();
    n.fx.select("notes.txt");
    n.fx.key(Key::F5);
    n.fx.key(Key::Enter);
    let started = runs.clone();
    n.until("the copy", |_| started.load(Ordering::SeqCst) == 1);
    n.fx.key(Key::F10);
    n.until("the tree", |fx| {
        fx.b.tree.as_ref().is_some_and(|t| t.rows_given)
    });
    n.down(false);
    drop(tx);
    n.up();
    n.quiet();
    n.until("its outcome", |fx| shows(fx, "cannot connect to box"));
    n.fx.drv.idle(&mut n.fx.b, 10);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(!std::fs::exists(n.put("alpha/notes.txt")).unwrap());
}
