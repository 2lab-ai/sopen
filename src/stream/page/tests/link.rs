//! 19 §3 on the page server: a worker over another connection in the running one's place — what
//! goes on there, what ends with the old one, whose word counts — and a lost connection told from
//! an answer. The old connection is held at a call, or lost, by the test ([`Ops`]), so the order
//! in which the two are heard is the test's.

use super::*;
use crate::remote::link::tests::{run, Host as At, Script};
use crate::remote::link::{Link as HostLink, Worker as LinkWorker};
use std::sync::atomic::AtomicUsize;

/// A view on a site of a page, a picture and a long file, and a way to other connections: each
/// asks on [`Net::next`].
struct Net {
    site: Site,
    v: View,
    /// What the connections made by [`Net::renew`] are asked.
    next: Ops,
    /// Connections asked for; what refuses them; they wait while it is locked.
    dialled: Arc<AtomicUsize>,
    refused: Arc<Mutex<Option<&'static str>>>,
    /// Connections given back: `old`, then the renewed ones.
    given: Arc<Mutex<Vec<&'static str>>>,
    script: Script,
    link: HostLink,
    worker: LinkWorker<Script>,
}

fn net() -> Net {
    let site = site();
    site.put("a.html", b"<!doctype html><title>t</title>\n");
    site.put("b.png", &binary(4 * KIB));
    site.put("long.bin", &binary(5 * MIB));
    let given = Arc::<Mutex<Vec<&'static str>>>::default();
    let back = given.clone();
    let options = Options {
        give_back: Some(Box::new(move |_| back.lock().unwrap().push("old"))),
        ..Options::viewer()
    };
    let v = view(&site, options);
    let script = Script::new();
    let (link, worker) = HostLink::stepped(script.clone());
    Net {
        site,
        v,
        next: Ops::default(),
        dialled: Arc::default(),
        refused: Arc::default(),
        given,
        script,
        link,
        worker,
    }
}

impl Net {
    fn renew(&self, now: bool) -> bool {
        let (count, no, ops) = (
            self.dialled.clone(),
            self.refused.clone(),
            self.next.clone(),
        );
        let dial: Dial = Box::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            match *no.lock().unwrap() {
                Some(why) => Err(anyhow::anyhow!(why)),
                None => Ok(Spy::boxed(Box::new(LocalFs::new()), &ops)),
            }
        });
        let given = self.given.clone();
        let back: GiveBack = Box::new(move |_| given.lock().unwrap().push("new"));
        (self.v.control).renew(dial, self.link.watch(), back, now)
    }

    fn dialled(&self) -> usize {
        self.dialled.load(Ordering::SeqCst)
    }

    fn failed(&self) -> bool {
        self.v.control.pulse().failed
    }

    /// The host is gone, or there again, as its link says.
    fn away(&mut self, away: bool) {
        self.script.told().host = [At::Answers, At::Gone][usize::from(away)];
        if away {
            self.script.told().master = None;
        }
        run(&self.script, &mut self.worker, 60);
        assert_eq!(self.link.watch().away(), away);
    }

    #[track_caller]
    fn until(&self, what: &str, done: impl Fn(&Net) -> bool) {
        let began = Instant::now();
        while !done(self) {
            assert!(began.elapsed() < HANG, "{what}: {:?}", self.next.lines());
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn why(got: &Got) -> &str {
    match &got.end {
        Some(Err(why)) => why,
        end => panic!("not failed: {end:?}"),
    }
}

/// A page whose every request had its answer: another connection takes the old one's place without
/// being made, until something is asked; then it is made once, and given back at the end — the
/// old one never.
#[test]
fn nt_an_idle_page_connects_at_its_next_request() {
    let mut n = net();
    assert!(fetch(&mut n.v, "a.html", None).ok());
    assert!(!n.failed());
    assert!(n.renew(false), "nothing waits for the old one");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(n.dialled(), 0, "nothing is asked by itself");
    for path in ["b.png", "a.html"] {
        assert!(fetch(&mut n.v, path, None).ok(), "{path}");
    }
    assert_eq!(n.dialled(), 1);
    let b = n.site.at("b.png");
    assert_eq!(n.next.lines()[0], format!("realpath {b}"));
    assert!(!n.v.ops.lines().iter().any(|l| l.contains("b.png")));
    n.v.table = None;
    n.until("given back", |n| !n.given.lock().unwrap().is_empty());
    assert_eq!(*n.given.lock().unwrap(), ["new"]);
}

/// A response the engine takes slowly waits between two pieces as the connection is replaced: it
/// goes on over the other one, on the same file, every byte in its place. Where the file is
/// another by then it fails, as at any reopen, and that is no lost connection.
#[test]
fn nt_a_response_between_two_pieces_goes_on_over_the_other_connection() {
    for changed in [false, true] {
        let mut n = net();
        let conn = Spy::boxed(Box::new(LocalFs::new()), &n.v.ops);
        n.v = view_on(
            conn,
            &n.site.root,
            Options::viewer(),
            Mode::Pull,
            n.v.ops.clone(),
        );
        let id = n.v.get("long.bin", None);
        // Its first window is out, and the engine takes none of it.
        n.v.ops
            .wait_for_nth(&format!("read {}", n.site.at("long.bin")), 16);
        n.until("parked", |n| n.v.control.pulse().turn.is_none());
        if changed {
            n.site.replace("long.bin", &binary(5 * MIB + 1));
        }
        assert!(n.renew(false));
        let got = n.v.answer(id);
        if changed {
            assert!(
                why(got).contains("changed since the page read it"),
                "{got:?}"
            );
        } else {
            assert!(got.ok(), "{:?}", got.end);
            assert!(got.body == binary(5 * MIB), "every byte in its place");
        }
        assert_eq!(n.dialled(), 1);
        assert!(!n.failed());
    }
}

/// "net": the old connection hangs with a request on it. It is not replaced behind that one's
/// back; told to, it is, and the new one answers while the old still hangs. What the old one
/// says in the end is its own: nothing of the new one's failed, and it is given back to nobody.
#[test]
fn nt_the_old_connections_late_word_is_its_own() {
    let mut n = net();
    let a = n.site.at("a.html");
    n.v.ops.hold(&format!("read {a}"));
    let old = n.v.get("a.html", None);
    n.v.ops.wait_for(&format!("read {a}"));
    let waits = n.v.get("b.png", None);
    let pulse = n.v.control.pulse();
    assert!(pulse.turn.is_some() && pulse.answers > 0, "{pulse:?}");
    assert!(!n.renew(false), "it may answer still");
    assert_eq!((n.dialled(), n.v.control.pulse().turn), (0, pulse.turn));
    assert!(n.renew(true));
    assert!(fetch(&mut n.v, "a.html", None).ok());
    n.v.ops.lose();
    assert!(why(n.v.answer(old)).contains("the connection was lost"));
    assert!(n.v.answer(waits).ok(), "what waited behind it goes on");
    assert!(!n.failed(), "the new one's word: {:?}", n.v.control.pulse());
    assert_eq!(n.dialled(), 1);
    n.v.table = None;
    n.until("given back", |n| !n.given.lock().unwrap().is_empty());
    assert_eq!(*n.given.lock().unwrap(), ["new"]);
}

/// A lost connection is told from an answer: a file outside the root, one that is not there and
/// one that changed failed for what the host said; a request without an answer, wherever its
/// steps were, for want of it — but not one the engine had stopped. The connection it was goes
/// back to nobody.
#[test]
fn nt_a_lost_connection_is_told_from_an_answer() {
    let mut n = net();
    n.site.link("out.html", "../outside/secret.html");
    assert_eq!(fetch(&mut n.v, "out.html", None).code(), 403);
    assert_eq!(fetch(&mut n.v, "nowhere.html", None).code(), 404);
    n.v.ops.fault(&format!("read {}", n.site.at("b.png")));
    assert!(fetch(&mut n.v, "b.png", None).failed());
    assert!(!n.failed(), "each is an answer");
    let png = n.site.at("b.png");
    n.v.ops.hold(&format!("realpath {png}"));
    let id = n.v.get("b.png", None);
    n.v.ops.wait_for_nth(&format!("realpath {png}"), 2);
    n.v.stop(id);
    n.v.ops.lose();
    n.until("its end", |n| n.v.control.pulse().turn.is_none());
    assert!(!n.failed(), "nobody waited for it");
    drop(n);
    for call in ["realpath", "stat", "open", "read"] {
        let mut n = net();
        let line = format!("{call} {}", n.site.at("a.html"));
        n.v.ops.hold(&line);
        let id = n.v.get("a.html", None);
        n.v.ops.wait_for(&line);
        n.v.ops.lose();
        // `open`'s own answer came before the loss: the read after it has none.
        assert!(why(n.v.answer(id)).contains("the connection was lost"));
        assert!(n.failed(), "{call}");
        n.v.table = None;
        std::thread::sleep(Duration::from_millis(20));
        assert!(n.given.lock().unwrap().is_empty(), "{call}");
    }
}

/// One read of many sent together gets no answer, and those after it do: the request failed for
/// want of that one, whatever came later — and the other way round, for what the host said first.
#[test]
fn nt_a_read_without_an_answer_among_others_is_a_loss() {
    for (lapse, fault, lost) in [(1, 9, true), (9, 1, false)] {
        let mut n = net();
        let long = n.site.at("long.bin");
        let read = |k: u64| format!("read {long} {} ", k * READ);
        n.v.ops.lapse(&read(lapse));
        n.v.ops.fault(&read(fault));
        assert!(fetch(&mut n.v, "long.bin", None).failed());
        assert_eq!(n.v.ops.count(&format!("read {long}")), 16, "the piece");
        assert_eq!(n.failed(), lost, "{:?}", n.v.control.pulse());
        assert_eq!(n.v.control.pulse().answers, 3 + 15, "all else answered");
        n.v.table = None;
        std::thread::sleep(Duration::from_millis(20));
        assert!(n.given.lock().unwrap().is_empty(), "nobody's to go on with");
    }
}

/// Nothing connects while the host is away; one that cannot be made is the host's failure, and
/// the requests after it do not try again one by one; a session its server refuses is not.
#[test]
fn nt_a_connection_that_is_not_made() {
    let mut n = net();
    n.away(true);
    assert!(n.renew(true));
    let got = fetch(&mut n.v, "a.html", None);
    assert_eq!(
        (why(&got), n.dialled(), n.failed()),
        ("no connection", 0, true)
    );
    n.away(false);
    *n.refused.lock().unwrap() = Some("cannot start sftp on box");
    assert!(n.renew(true));
    for path in ["a.html", "b.png"] {
        let got = fetch(&mut n.v, path, None);
        assert_eq!(why(&got), "cannot start sftp on box", "{path}");
    }
    assert_eq!((n.dialled(), n.failed()), (1, true));
    *n.refused.lock().unwrap() = Some("Session open refused by peer");
    assert!(n.renew(true));
    let got = fetch(&mut n.v, "a.html", None);
    assert_eq!(why(&got), crate::stream::SESSION_REFUSED);
    assert!(!n.failed(), "the host answered");
}

/// The view closed while the other connection is made, the old one still hanging: the connection
/// that comes is let go at once, for all that the old one holds.
#[test]
fn nt_a_page_closed_during_a_retry() {
    let mut n = net();
    let a = n.site.at("a.html");
    n.v.ops.hold(&format!("read {a}"));
    n.v.get("a.html", None);
    n.v.ops.wait_for(&format!("read {a}"));
    let refused = n.refused.clone();
    let gate = refused.lock().unwrap();
    assert!(n.renew(true));
    n.v.get("b.png", None);
    n.until("connecting", |n| n.dialled() == 1);
    n.v.table = None;
    drop(gate);
    n.until("let go", |n| !n.given.lock().unwrap().is_empty());
    assert_eq!(*n.given.lock().unwrap(), ["new"]);
    assert_eq!(n.next.lines(), [String::new(); 0], "nothing asked on it");
    assert!(!n.renew(true), "closed");
    n.v.ops.lose();
}

/// The preview's budget is the page's, not the connection's: loaded again it starts anew.
#[test]
fn nt_a_page_loaded_again_has_its_budget_again() {
    let mut n = net();
    n.site.put("big.bin", &binary(20 * MIB));
    n.v = view(&n.site, Options::preview());
    assert!(fetch(&mut n.v, "big.bin", None).ok());
    assert!(n.renew(false));
    assert!(fetch(&mut n.v, "big.bin", None).failed(), "past 32 MiB");
    assert!(n.v.control.cut());
    n.v.control.anew();
    assert!(fetch(&mut n.v, "big.bin", None).ok());
    assert!(!n.v.control.cut());
}

/// Over SFTP itself: a connection cut, and one that hangs, are lost ones; another serves the page.
#[test]
fn nt_over_sftp_a_cut_and_a_silent_connection() {
    for silent in [false, true] {
        let mut n = net();
        let host = crate::remote::Hosted::new(&n.site.root);
        if !host.there() {
            return;
        }
        let conn = Box::new(host.connect().unwrap());
        n.v = view_on(
            conn,
            &n.site.root,
            Options::viewer(),
            Mode::Push,
            Ops::default(),
        );
        assert!(fetch(&mut n.v, "a.html", None).ok());
        let old = match silent {
            true => {
                host.silence();
                let id = n.v.get("b.png", None);
                n.until("asked", |n| n.v.control.pulse().turn.is_some());
                id
            }
            false => {
                host.cut();
                let id = n.v.get("b.png", None);
                assert!(n.v.answer(id).failed());
                id
            }
        };
        assert_eq!(n.failed(), !silent, "{:?}", n.v.got.get(&old));
        host.refuse(None);
        let again = host.clone();
        let dial: Dial = Box::new(move || Ok(Box::new(again.connect()?)));
        let renewed = (n.v.control).renew(dial, n.link.watch(), Box::new(drop), silent);
        assert!(renewed);
        assert!(fetch(&mut n.v, "b.png", None).ok(), "silent: {silent}");
        assert_eq!((host.asked(), n.failed()), (2, false));
        n.v.table = None;
        host.end_sessions();
        n.until("no session left", |_| host.live() == 0);
    }
}
