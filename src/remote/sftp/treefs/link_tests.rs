//! 19 §3 on the tree's worker: what a loss leaves without an answer is said by nobody, waits for
//! the host and is asked again over one other connection; what the host refuses, and what it
//! gives no answer to over that one either, is said as ever.

use super::hosted::Hosted;
use super::*;
use crate::remote::link::tests::{run, Host, Script};
use crate::remote::link::{Link, Worker as LinkWorker};
use std::os::unix::fs::PermissionsExt as _;

const HANG: Duration = Duration::from_secs(60);
const LIST: u8 = 11;
const READ: u8 = 12;
const STAT: u8 = 17;

/// The worker on a host with a folder `a` holding a file, a folder of 40 folders of 1 KB each
/// (`deep`), one it may not read (`shut`) and a link to `a` (`to-a`).
struct Net {
    _tmp: tempfile::TempDir,
    dir: String,
    host: Hosted,
    tree: Box<dyn TreeFs>,
    script: Script,
    link: Link,
    worker: LinkWorker<Script>,
    got: Vec<Reply>,
    next: u64,
}

impl Drop for Net {
    fn drop(&mut self) {
        let shut = format!("{}/shut", self.dir);
        let _ = std::fs::set_permissions(shut, std::fs::Permissions::from_mode(0o700));
    }
}

fn net(request: Duration) -> Option<Net> {
    let tmp = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(tmp.path()).unwrap();
    let dir = dir.to_str().unwrap().to_string();
    std::fs::create_dir_all(format!("{dir}/a")).unwrap();
    std::fs::write(format!("{dir}/a/file"), "12345").unwrap();
    for n in 0..40 {
        std::fs::create_dir_all(format!("{dir}/deep/{n:02}")).unwrap();
        std::fs::write(format!("{dir}/deep/{n:02}/kb"), [0; 1000]).unwrap();
    }
    std::os::unix::fs::symlink("a", format!("{dir}/to-a")).unwrap();
    std::fs::create_dir(format!("{dir}/shut")).unwrap();
    let unreadable = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(format!("{dir}/shut"), unreadable).unwrap();
    let host = Hosted::new(&dir);
    if !host.there() {
        return None;
    }
    let timing = Timing {
        not_answering: Duration::from_millis(50),
        request,
        progress: Duration::ZERO,
        ..Timing::default()
    };
    let mut tree = host.tree_with(timing).unwrap();
    let script = Script::new();
    let (link, worker) = Link::stepped(script.clone());
    tree.link(link.watch());
    Some(Net {
        _tmp: tmp,
        dir,
        host,
        tree,
        script,
        link,
        worker,
        got: Vec::new(),
        next: 1,
    })
}

impl Net {
    fn ask(&mut self, ask: Ask) -> u64 {
        self.next += 1;
        self.tree.send(self.next, 0, ask);
        self.next
    }

    fn list(&mut self, name: &str) -> u64 {
        self.ask(Ask::List {
            path: format!("{}/{name}", self.dir),
            budget: None,
            guard: Vec::new(),
        })
    }

    fn scan(&mut self, budget: Option<ScanBudget>) -> u64 {
        self.ask(Ask::Scan(ScanAsk {
            start: vec![format!("{}/deep", self.dir)],
            budget,
            ..ScanAsk::default()
        }))
    }

    /// A folder `many` whose names come in several answers.
    fn many(&self) {
        std::fs::create_dir(format!("{}/many", self.dir)).unwrap();
        for k in 0..250 {
            std::fs::write(format!("{}/many/{k:03}", self.dir), "").unwrap();
        }
    }

    /// A scan of the folder `name`, each folder's listing within `listing`.
    fn scan_of(&mut self, name: &str, budget: Option<ScanBudget>, listing: Duration) -> u64 {
        let listing = Budget {
            entries: 10_000,
            time: listing,
        };
        self.ask(Ask::Scan(ScanAsk {
            start: vec![format!("{}/{name}", self.dir)],
            budget,
            listing: Some(listing),
            ..ScanAsk::default()
        }))
    }

    /// The host is gone, and its link knows.
    fn down(&mut self) {
        self.script.cut();
        self.script.told().master = None;
        self.worker.turn();
        assert!(self.link.watch().away());
    }

    /// It answers again: the link is up, over another master.
    fn up(&mut self) {
        self.host.refuse(None);
        self.script.told().host = Host::Answers;
        run(&self.script, &mut self.worker, 60);
        assert!(!self.link.watch().away());
        self.tree.back(Back::Raised);
    }

    #[track_caller]
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Net) -> bool) {
        let began = Instant::now();
        while !done(self) {
            assert!(began.elapsed() < HANG, "{what}: {:?}", self.got);
            while let Some(reply) = self.tree.next(Duration::from_millis(5)) {
                self.got.push(reply);
            }
        }
    }

    /// The link looks, and finds the host, until `done`: as it does after each request that got no
    /// answer, whenever the worker comes to know of that.
    #[track_caller]
    fn looks_until(&mut self, what: &str, done: impl Fn(&Net) -> bool) {
        self.until(what, |n| {
            n.tree.back(Back::Looked);
            done(n)
        });
    }

    fn said(&self, id: u64) -> bool {
        let said = |r: &Reply| r.id == id && r.got != Got::NotAnswering;
        self.got.iter().any(said)
    }

    /// The last answer to `id`, waited for.
    #[track_caller]
    fn last(&mut self, id: u64) -> Got {
        let ended = |got: &Got| {
            let on_its_way = matches!(
                got,
                Got::NotAnswering | Got::Scan(Scanned { end: None, .. })
            );
            !on_its_way
        };
        self.until("an answer", |n| {
            n.got.iter().any(|r| r.id == id && ended(&r.got))
        });
        let mut got = self.got.iter().filter(|r| r.id == id && ended(&r.got));
        let last = got.next().unwrap().got.clone();
        assert!(got.next().is_none(), "one answer: {:?}", self.got);
        last
    }

    /// Nothing is said of `id` but that it does not answer, for as long as the worker takes to
    /// see all it was told.
    fn unsaid(&mut self, id: u64) {
        // Its answer, or its failure, would be there by then: it takes no request to know that
        // there is no channel.
        for _ in 0..20 {
            while let Some(reply) = self.tree.next(Duration::from_millis(5)) {
                self.got.push(reply);
            }
        }
        let said = |r: &&Reply| r.id == id && r.got != Got::NotAnswering;
        let said: Vec<_> = self.got.iter().filter(said).collect();
        assert!(said.is_empty(), "{said:?}");
    }
}

fn children(got: &Got) -> usize {
    match got {
        Got::Listed(Ok(listing)) if listing.complete => listing.children.len(),
        got => panic!("no whole listing: {got:?}"),
    }
}

fn failed_with(got: &Got) -> &str {
    match got {
        Got::Listed(Err(why)) => why,
        got => panic!("not a failed listing: {got:?}"),
    }
}

/// The connections cut: what was under way, and what is asked while the host is away, is said by
/// nobody and connects nothing; the host back, all of it is answered over one new session.
#[test]
fn nt_a_cut_connections_requests_wait_for_the_host() {
    let Some(mut n) = net(HANG) else { return };
    n.host.silence();
    let before = n.list("a");
    n.until("under way", |n| n.host.sent(LIST) == 1);
    n.host.cut();
    n.down();
    let meanwhile = n.list("deep");
    let home = n.ask(Ask::Home(None));
    let mounts = n.ask(Ask::Mounts);
    for id in [before, meanwhile, home, mounts] {
        n.unsaid(id);
    }
    assert_eq!(n.host.asked(), 1, "nothing connects");
    n.up();
    assert_eq!(children(&n.last(before)), 1);
    assert_eq!(children(&n.last(meanwhile)), 40);
    let dir = n.dir.clone();
    assert!(matches!(n.last(home), Got::Home(Ok(home)) if home.path == dir));
    let Got::Mounts(m) = n.last(mounts) else {
        panic!("no mounts");
    };
    assert!(m.statvfs && (m.macos || m.table.is_some()), "{m:?}");
    assert_eq!(n.host.asked(), 2);
}

/// "net": the old connection hangs and never ends, new ones pass. What it was asked is asked over
/// the new one at once, and its own end is waited for by nobody.
#[test]
fn nt_a_silent_connections_requests_go_over_the_new_one() {
    let Some(mut n) = net(HANG) else { return };
    n.host.silence();
    let ids: Vec<u64> = (0..20).map(|_| n.list("a")).collect();
    n.until("as many as may be", |n| n.host.sent(LIST) == IN_FLIGHT);
    n.down();
    n.up();
    for id in ids {
        assert_eq!(children(&n.last(id)), 1);
    }
    assert_eq!(n.host.asked(), 2);
    n.tree.close();
    n.until("both sessions closed", |n| n.host.live() == 0);
}

/// How a scan loses the host: its connection cut; silent, as the link soon knows; silent, the
/// scan's time over and its connection ended before the link does.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lost {
    Cut,
    Silent,
    SilentLong,
}

/// A scan goes on where the loss cut it, its total exact and its clock without the time the host
/// was away — of which a silent one says nothing. (Its folders one by one, so that some are left.)
#[test]
fn nt_a_scan_goes_on_where_it_was_cut() {
    let one = |lost: Lost| {
        let Some(mut n) = net(HANG) else { return };
        let budget = ScanBudget {
            time: Duration::from_secs(5),
            listings: 1000,
            entries: 100_000,
        };
        n.host.mute(Some(LIST));
        let id = n.scan(Some(budget));
        n.until("its first folder", |n| n.host.sent(LIST) == 1);
        match lost {
            Lost::Cut => n.host.cut(),
            _ => n.host.silence(),
        }
        n.host.mute(None);
        if lost != Lost::SilentLong {
            n.down();
        }
        // Longer than its budget.
        std::thread::sleep(budget.time + Duration::from_millis(100));
        n.unsaid(id);
        if lost == Lost::SilentLong {
            n.host.cut();
            n.unsaid(id);
            n.down();
        }
        n.up();
        let Got::Scan(whole) = n.last(id) else {
            panic!("not a scan's end");
        };
        let t = whole.totals;
        assert_eq!(whole.end, Some(ScanEnd::Complete), "{lost:?}: {t:?}");
        assert_eq!((t.bytes, t.listings, t.unread), (40_000, 41, 0), "{lost:?}");
        assert!(t.time < budget.time, "{lost:?}: {t:?}");
    };
    std::thread::scope(|s| {
        for lost in [Lost::Cut, Lost::Silent, Lost::SilentLong] {
            s.spawn(move || one(lost));
        }
    });
}

/// A folder that hangs, at once or half way, on a host that is there: a scan whose time is over
/// ends once a look has found the host — not before: it may be gone — with what it has, the
/// folder left for a resume; no other connection is made for it.
#[test]
fn nt_a_scan_of_a_folder_that_hangs_ends() {
    for half_way in [false, true] {
        let Some(mut n) = net(HANG) else { return };
        n.many();
        match half_way {
            false => n.host.mute(Some(LIST)),
            true => n.host.mute_after(Some(READ), 1),
        }
        // Its time over before the silence is one.
        let budget = ScanBudget {
            time: Duration::from_millis(40),
            listings: 1000,
            entries: 100_000,
        };
        let id = n.scan_of("many", Some(budget), Duration::from_millis(10));
        std::thread::sleep(2 * budget.time);
        n.unsaid(id);
        n.looks_until("ended", |n| n.said(id));
        let Got::Scan(s) = n.last(id) else {
            panic!("not a scan's end");
        };
        let left = vec![format!("{}/many", n.dir)];
        assert_eq!(s.end, Some(ScanEnd::Budget(left)), "{half_way}");
        assert!(s.totals.time >= budget.time, "{:?}", s.totals);
        assert_eq!(n.host.asked(), 1);
    }
}

/// A scan's folder whose names stop coming half way is not one listed in part: it waits for the
/// host, and is listed whole. One whose names come, but not in its time, is as ever.
#[test]
fn nt_a_scan_counts_no_folder_cut_half_way() {
    let one = |silent: bool| {
        let Some(mut n) = net(HANG) else { return };
        n.many();
        n.host.mute_after(Some(READ), 1);
        let time = Duration::from_secs(2);
        let id = n.scan_of("many", None, time);
        n.until("half way", |n| n.host.sent(READ) == 2);
        if silent {
            n.host.silence();
        }
        std::thread::sleep(time);
        n.unsaid(id);
        if !silent {
            n.host.cut();
        }
        n.host.mute(None);
        n.down();
        n.unsaid(id);
        n.up();
        let mut ended = |id| match n.last(id) {
            Got::Scan(s) => (s.end, s.totals.entries, s.totals.partial, s.totals.unread),
            got => panic!("not a scan's end: {got:?}"),
        };
        let whole = (Some(ScanEnd::Complete), 250, 0, 0);
        assert_eq!(ended(id), whole, "silent: {silent}");
        let id = n.scan_of("many", None, Duration::ZERO);
        let Got::Scan(s) = n.last(id) else {
            panic!("not a scan's end");
        };
        assert_eq!((s.end, s.totals.partial), (Some(ScanEnd::Complete), 1));
        assert!((1..250).contains(&s.totals.entries), "{:?}", s.totals);
    };
    std::thread::scope(|s| {
        for silent in [false, true] {
            s.spawn(move || one(silent));
        }
    });
}

/// What the host answered with a refusal is said at once, link or none: a folder that may not be
/// read, one that is gone.
#[test]
fn nt_a_refusal_is_an_answer() {
    let Some(mut n) = net(HANG) else { return };
    for name in ["shut", "nowhere"] {
        let id = n.list(name);
        let got = n.last(id);
        assert!(failed_with(&got).starts_with("cannot list"), "{got:?}");
    }
    assert_eq!(n.host.asked(), 1);
}

/// A request that loses its answer half way — a link's target not read — is no listing without
/// that link: it is asked again whole.
#[test]
fn nt_a_listing_cut_at_a_links_target_is_not_an_answer() {
    let Some(mut n) = net(Duration::from_millis(300)) else {
        return;
    };
    n.host.mute(Some(STAT));
    let id = n.list("");
    n.until("its link's target", |n| n.host.sent(STAT) == 1);
    n.host.mute(None);
    n.looks_until("asked again", |n| n.host.asked() == 2);
    let Got::Listed(Ok(listing)) = n.last(id) else {
        panic!("{:?}", n.got);
    };
    let link = listing.children.iter().find(|c| c.name == "to-a").unwrap();
    assert_eq!(link.kind, Kind::Link(Target::Dir));
}

/// The connection lost alone, the host there: one other once a look has found it. A folder that
/// gives no answer over that one either is said at the next look, and takes no third; back after
/// a loss it is asked again.
#[test]
fn nt_a_folder_that_hangs_takes_one_connection() {
    let Some(mut n) = net(Duration::from_millis(300)) else {
        return;
    };
    n.host.mute(Some(LIST));
    let id = n.list("a");
    n.until("asked", |n| n.host.sent(LIST) == 1);
    n.looks_until("another", |n| n.host.asked() == 2);
    n.looks_until("said", |n| n.said(id));
    let got = n.last(id);
    assert!(failed_with(&got).contains("no reply in"), "{got:?}");
    assert_eq!(n.host.asked(), 2, "no third");
    // The rest of it goes on.
    let other = n.ask(Ask::Resolve(n.dir.clone()));
    assert!(matches!(n.last(other), Got::Resolved(Ok(_))));
    // The mount came back with the host.
    n.host.mute(None);
    let id = n.list("a");
    n.down();
    n.up();
    assert_eq!(children(&n.last(id)), 1);
}

/// The channel gone twice with no loss of the link between: the second time what is asked is said
/// to have no connection, a scan under way ends where it is, never whole, until a key of the
/// owner's, which connects once more.
#[test]
fn nt_a_connection_gone_again_waits_for_a_key() {
    let Some(mut n) = net(HANG) else { return };
    let first = n.list("a");
    n.last(first);
    let cut = |n: &mut Net| {
        let before = n.host.sent(LIST);
        n.host.mute(Some(LIST));
        let (id, scan) = (n.list("deep"), n.scan(None));
        n.until("under way", |n| n.host.sent(LIST) == before + 2);
        n.host.end_sessions();
        n.host.mute(None);
        n.unsaid(id);
        (id, scan)
    };
    let scanned = |n: &mut Net, id| match n.last(id) {
        Got::Scan(s) => (s.end.unwrap(), s.totals.listings),
        got => panic!("not a scan's end: {got:?}"),
    };
    let (id, scan) = cut(&mut n);
    n.looks_until("another", |n| n.host.asked() == 2);
    assert_eq!(children(&n.last(id)), 40);
    assert_eq!(scanned(&mut n, scan), (ScanEnd::Complete, 41));
    let (id, scan) = cut(&mut n);
    let (waits, later) = (n.list("a"), n.scan(None));
    n.looks_until("said", |n| n.said(id));
    failed_with(&n.last(id));
    assert_eq!(failed_with(&n.last(waits)), "no connection");
    let left = ScanEnd::Budget(vec![format!("{}/deep", n.dir)]);
    for scan in [scan, later] {
        assert_eq!(scanned(&mut n, scan), (left.clone(), 0), "never whole");
    }
    let asked = n.list("a");
    assert_eq!(failed_with(&n.last(asked)), "no connection");
    assert_eq!(n.host.asked(), 2);
    n.tree.back(Back::Key);
    let asked = n.list("a");
    assert_eq!(children(&n.last(asked)), 1);
    assert_eq!(n.host.asked(), 3);
}

/// The host back over another master whose server refuses one session more, the tree's own alive:
/// it goes on over that one, asked again what it had not answered, nothing of it unreadable, and
/// no key asks for another.
#[test]
fn nt_a_refused_session_leaves_a_living_one() {
    let limit = Duration::from_secs(2);
    let Some(mut n) = net(limit) else { return };
    n.host.mute(Some(LIST));
    let id = n.list("a");
    std::thread::sleep(limit + Duration::from_millis(200));
    n.unsaid(id);
    n.host.mute(None);
    n.host.refuse(Some("Session open refused by peer"));
    n.tree.back(Back::Raised);
    assert_eq!(children(&n.last(id)), 1);
    for why in [Back::Looked, Back::Key] {
        let (id, scan) = (n.list("deep"), n.scan(None));
        assert_eq!(children(&n.last(id)), 40, "{why:?}");
        let Got::Scan(s) = n.last(scan) else {
            panic!("not a scan's end");
        };
        assert_eq!((s.end, s.totals.listings), (Some(ScanEnd::Complete), 41));
        assert_eq!(n.host.asked(), 2, "{why:?}");
        n.tree.back(why);
    }
    let last = n.list("a");
    n.last(last);
    assert_eq!(n.host.asked(), 2);
}

/// The same, the tree's own one hanging: what it is asked is said to be refused, in the words that
/// tell what to do, after one more try at the look its silence brings — and no other comes until a
/// key's, once there is room.
#[test]
fn nt_a_refused_session_whose_old_one_hangs_is_said() {
    let Some(mut n) = net(Duration::from_millis(500)) else {
        return;
    };
    n.host.silence();
    n.host.refuse(Some("Session open refused by peer"));
    n.tree.back(Back::Raised);
    let id = n.list("a");
    n.looks_until("said", |n| n.said(id));
    assert_eq!(failed_with(&n.last(id)), crate::stream::SESSION_REFUSED);
    assert_eq!(n.host.asked(), 3);
    let id = n.list("a");
    n.looks_until("said", |n| n.said(id));
    failed_with(&n.last(id));
    assert_eq!(n.host.asked(), 3, "no other");
    n.host.refuse(None);
    n.tree.back(Back::Key);
    let id = n.list("a");
    assert_eq!(children(&n.last(id)), 1);
    assert_eq!(n.host.asked(), 4);
}

/// A server that refuses one session more answered: said at once, in the words that tell what to
/// do, and nothing is tried again by itself.
#[test]
fn nt_a_refused_session_is_said() {
    let Some(mut n) = net(HANG) else { return };
    n.host.silence();
    let id = n.list("a");
    n.until("under way", |n| n.host.sent(LIST) == 1);
    n.host.cut();
    n.down();
    n.unsaid(id);
    let waits = n.list("deep");
    n.host.refuse(Some("Session open refused by peer"));
    n.script.told().host = Host::Answers;
    run(&n.script, &mut n.worker, 60);
    n.tree.back(Back::Raised);
    for id in [id, waits] {
        assert_eq!(failed_with(&n.last(id)), crate::stream::SESSION_REFUSED);
    }
    assert_eq!(n.host.asked(), 2);
}

/// The tree closed while its worker connects again: the session that comes is closed, and the old
/// one with it.
#[test]
fn nt_a_tree_closed_during_a_retry_leaves_no_session() {
    let Some(mut n) = net(HANG) else { return };
    n.host.silence();
    n.list("a");
    n.until("under way", |n| n.host.sent(LIST) == 1);
    n.down();
    n.host.gate(true);
    n.up();
    n.until("connecting", |n| n.host.asked() == 2);
    n.tree.close();
    n.host.gate(false);
    n.until("no session left", |n| n.host.live() == 0);
}

/// Handles that may be left open on the server renew the connection, but not while the host is
/// away: nothing but its link connects then.
#[test]
fn nt_nothing_connects_while_the_host_is_away() {
    let Some(mut n) = net(Duration::from_millis(100)) else {
        return;
    };
    n.host.silence();
    // Two rounds of 16 orphans: the limit is 32.
    let ids: Vec<u64> = (0..40).map(|_| n.list("a")).collect();
    n.until("the first round", |n| n.host.sent(LIST) == IN_FLIGHT);
    n.down();
    std::thread::sleep(Duration::from_millis(500));
    for &id in &ids {
        n.unsaid(id);
    }
    assert_eq!((n.host.asked(), n.host.sent(LIST)), (1, IN_FLIGHT));
    n.up();
    assert!(ids.iter().all(|&id| children(&n.last(id)) == 1));
    assert_eq!(n.host.asked(), 2);
}
