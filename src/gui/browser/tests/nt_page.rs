//! 19 §3 on a page: the page drawn stays while the host is away, and it is loaded again once,
//! where a request of it had no answer — never where every one had. On the test kit's engine,
//! which asks as WebKit would and records each load asked of it; the host's sessions are lost or
//! hang as the test says ([`Meter`]).

use super::nv::{net, Net, NO_CONNECTION};
use super::page::{answer, count, loads};
use super::*;
use crate::gui::testkit::command;
use crate::gui::web::fake::{Did, FakeEngine};
use crate::gui::web::Event as WebEvent;
use crate::scheme::{Call, RequestId};
use std::cell::RefCell;
use std::time::Instant;

const INDEX: &str = "<!doctype html><img src=0.png><img src=1.png>";

/// The browser on host `box`, a page there with ten pictures, and this thread's engine the fake.
fn paged(mode: view::Mode) -> (Net, FakeEngine) {
    let fake = FakeEngine::native();
    fake.install();
    let names: Vec<String> = (0..10).map(|n| format!("{n}.png")).collect();
    let mut files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"png"[..])).collect();
    files.extend([("index.html", INDEX.as_bytes()), ("next.html", b"<p>next")]);
    (net(mode, &files), fake)
}

/// The page on screen as WebKit says it: view 0's document asked for and answered, then its first
/// `pictures`; the row says it is loaded.
fn load(n: &mut Net, fake: &FakeEngine, pictures: usize) {
    n.until("a view", |_| fake.views() == 1);
    fake.events(0).send(WebEvent::Loading);
    ok(fake, "index.html");
    fake.events(0).send(WebEvent::Document("index.html".into()));
    for i in 0..pictures {
        ok(fake, &format!("{i}.png"));
    }
    fake.events(0).send(WebEvent::Finished);
    n.fx.settle();
    n.fx.drv.idle(&mut n.fx.b, 2);
}

/// Enter on the page, all of it there.
fn enter(n: &mut Net, fake: &FakeEngine) {
    n.fx.select("index.html");
    n.fx.key(Key::Enter);
    load(n, fake, 10);
    n.asked.store(0, Ordering::SeqCst);
    fake.take(0);
}

/// `failed`, and the requests whose failure the glue is told now.
fn failed_now(fake: &FakeEngine, failed: &mut Vec<RequestId>) -> Vec<RequestId> {
    let calls = fake.pump(0).into_iter();
    failed.extend(calls.filter_map(|(id, call)| matches!(call, Call::Fail(_)).then_some(id)));
    failed.clone()
}

fn ask(fake: &FakeEngine, path: &str) -> RequestId {
    fake.request(0, &fake.host(0).url(path), None)
}

/// `path` asked and answered whole.
#[track_caller]
fn ok(fake: &FakeEngine, path: &str) {
    let (head, _, failed) = answer(fake, 0, ask(fake, path));
    assert_eq!(
        (head.map(|h| h.code()), failed),
        (Some(200), None),
        "{path}"
    );
}

/// The loads and reloads asked of the view since the last call.
fn asked_of(fake: &FakeEngine) -> (usize, usize) {
    let calls = fake.take(0);
    (loads(&calls).len(), count(&calls, &Did::Reload))
}

/// A page all of whose requests were answered: it stays as it is, whatever happens to the host —
/// scrolled, typed into — and is not loaded again; nor does it connect, until it asks for more,
/// a picture come into view or a link clicked: that goes over one new session.
#[test]
fn nt_a_page_that_has_all_it_asked_for_is_not_loaded_again() {
    let (mut n, fake) = paged(view::Mode::Dual);
    enter(&mut n, &fake);
    for silent in [false, true] {
        match silent {
            true => n.meter.silence(),
            false => {}
        }
        n.cut();
        n.fx.drv.idle(&mut n.fx.b, 5);
        n.back();
        n.fx.drv.idle(&mut n.fx.b, 10);
        std::thread::sleep(Duration::from_millis(50));
        n.fx.drv.idle(&mut n.fx.b, 10);
        assert_eq!(asked_of(&fake), (0, 0), "silent: {silent}");
        assert_eq!((n.asked(), fake.views()), (0, 1));
        ok(&fake, "3.png");
        ok(&fake, "next.html");
        assert_eq!(n.asked(), 1, "one session");
        assert_eq!(asked_of(&fake), (0, 0));
        n.asked.store(0, Ordering::SeqCst);
    }
    // An idle hour asks nothing.
    run_for(&mut n, 3600);
    assert_eq!((n.asked(), asked_of(&fake)), (0, (0, 0)));
}

impl Net {
    /// A request asked of a silent session hangs on it.
    fn hangs(&mut self) {
        let meter = self.meter.clone();
        self.until("a request that hangs", |_| meter.hanging() == 1);
    }
}

fn run_for(n: &mut Net, secs: u64) {
    crate::remote::link::tests::run(&n.script, &mut n.worker, secs);
    n.fx.drv.idle(&mut n.fx.b, 5);
}

/// A page with some of its files still on their way as the host goes: it stays, says nothing of
/// its own beside the status row, and nothing connects. Back, it is loaded again, once, in the
/// same view — so at its scroll place — and all of it comes over one session.
#[test]
fn nt_a_page_missing_files_is_loaded_again_once() {
    let (mut n, fake) = paged(view::Mode::Dual);
    n.fx.select("index.html");
    n.fx.key(Key::Enter);
    n.until("a view", |_| fake.views() == 1);
    fake.events(0).send(WebEvent::Loading);
    ok(&fake, "index.html");
    fake.events(0).send(WebEvent::Document("index.html".into()));
    (0..6).for_each(|i| ok(&fake, &format!("{i}.png")));
    n.cut();
    let late: Vec<_> = (6..10).map(|i| ask(&fake, &format!("{i}.png"))).collect();
    let failed = RefCell::new(Vec::new());
    n.until("each fails", |_| {
        failed_now(&fake, &mut failed.borrow_mut()) == late
    });
    fake.events(0).send(WebEvent::Finished);
    n.fx.drv.idle(&mut n.fx.b, 5);
    assert_eq!(n.status(), NO_CONNECTION);
    fake.take(0);
    n.back();
    n.until("loaded again", |_| count(&fake.calls(0), &Did::Reload) == 1);
    n.fx.drv.idle(&mut n.fx.b, 10);
    load(&mut n, &fake, 10);
    assert_eq!((asked_of(&fake), fake.views()), ((0, 1), 1));
    assert_eq!(n.asked(), 1, "one session");
    assert!(!shows(&n.fx, "did not load"));
    // Down and back again: it has all of it now.
    n.cut();
    n.back();
    n.fx.drv.idle(&mut n.fx.b, 10);
    assert_eq!(asked_of(&fake), (0, 0));
}

/// The page's first load cut off: there is nothing to reload, so it is asked for again.
#[test]
fn nt_a_page_whose_first_load_was_cut_off_comes() {
    let (mut n, fake) = paged(view::Mode::Dual);
    n.fx.select("index.html");
    n.fx.key(Key::Enter);
    n.until("a view", |_| fake.views() == 1);
    fake.events(0).send(WebEvent::Loading);
    n.cut();
    let first = ask(&fake, "index.html");
    let (_, _, why) = answer(&fake, 0, first);
    fake.events(0)
        .send(WebEvent::Failed(why.expect("no session")));
    n.until_shown("the page did not load");
    assert_eq!(asked_of(&fake).0, 1);
    n.back();
    n.until("asked for again", |_| loads(&fake.calls(0)).len() == 1);
    assert_eq!(loads(&fake.calls(0)), [fake.host(0).url("index.html")]);
    load(&mut n, &fake, 10);
    assert_eq!((asked_of(&fake), n.asked()), ((1, 0), 1));
    assert!(!shows(&n.fx, "did not load"));
}

/// "net": the old session hangs with a request on it. The host back, it has a moment to answer;
/// it does not, and the page is loaded again over another, whose answers come at once. The old
/// one's failure, when it comes at last, is nobody's.
#[test]
fn nt_a_page_waiting_on_a_session_that_hangs_is_loaded_again() {
    let (mut n, fake) = paged(view::Mode::Dual);
    enter(&mut n, &fake);
    n.meter.silence();
    let hangs = ask(&fake, "3.png");
    n.hangs();
    n.script.cut();
    n.script.told().master = None;
    n.worker.turn();
    n.fx.drv.idle(&mut n.fx.b, 1);
    assert_eq!(n.status(), NO_CONNECTION);
    n.back();
    n.fx.drv.idle(&mut n.fx.b, 1);
    assert_eq!(
        (asked_of(&fake), n.asked()),
        ((0, 0), 0),
        "it may answer still"
    );
    n.until("loaded again", |_| count(&fake.calls(0), &Did::Reload) == 1);
    load(&mut n, &fake, 10);
    n.meter.lose();
    // (WebKit had stopped it with the page it was of; here its word comes.)
    let _ = hangs;
    std::thread::sleep(Duration::from_millis(50));
    n.fx.drv.idle(&mut n.fx.b, 10);
    assert_eq!((asked_of(&fake), n.asked()), ((0, 1), 1));
}

/// The host back over another master while the page's own session goes on: what it was asked it
/// answers, and the page is left alone.
#[test]
fn nt_a_session_that_answers_after_all_keeps_its_page() {
    let (mut n, fake) = paged(view::Mode::Dual);
    enter(&mut n, &fake);
    let gate = Gate::default();
    *n.fx.b.conn.lock().unwrap() = gated(&gate, "list_entries")().unwrap();
    n.script.told().master = Some((77, false));
    n.worker.turn();
    n.fx.drv.idle(&mut n.fx.b, 3);
    ok(&fake, "3.png");
    gate.release();
    n.fx.drv.idle(&mut n.fx.b, 3);
    assert_eq!(asked_of(&fake), (0, 0));
    assert!(!n.fx.b.host_away());
}

/// The page's session lost alone: loaded again once the link has looked and found the host, over
/// one other. That one lost as well with no loss of the link's between, the page is left —
/// a folder of it on a mount that hangs would take one session after another — until Cmd/Ctrl+R.
#[test]
fn nt_a_page_whose_session_is_lost_alone_is_loaded_again_once() {
    let (mut n, fake) = paged(view::Mode::Dual);
    enter(&mut n, &fake);
    let look = |n: &mut Net| {
        n.script.told().reports += 1;
        n.worker.turn();
        n.fx.drv.idle(&mut n.fx.b, 10);
    };
    let fail = |n: &mut Net| {
        n.meter.lose();
        assert!(answer(&fake, 0, ask(&fake, "3.png")).2.is_some());
        n.fx.drv.idle(&mut n.fx.b, 5);
    };
    fail(&mut n);
    assert_eq!(asked_of(&fake), (0, 0), "not before the look");
    look(&mut n);
    assert_eq!(asked_of(&fake), (0, 1));
    load(&mut n, &fake, 10);
    fail(&mut n);
    look(&mut n);
    look(&mut n);
    assert_eq!((asked_of(&fake), n.asked()), ((0, 0), 1));
    n.fx.drv.key(&mut n.fx.b, Key::R, command(false));
    assert_eq!(asked_of(&fake), (0, 1));
    ok(&fake, "3.png");
    assert_eq!(n.asked(), 2);
}

/// Cmd/Ctrl+R: a session of its own at any time, so that one that hangs keeps nobody; pressed
/// while the host is away nothing is asked of the engine — the page would go — until it is back,
/// then once.
#[test]
fn nt_a_reload_takes_a_new_session_at_any_time() {
    let (mut n, fake) = paged(view::Mode::Dual);
    enter(&mut n, &fake);
    let reload = |n: &mut Net| n.fx.drv.key(&mut n.fx.b, Key::R, command(false));
    n.meter.silence();
    ask(&fake, "3.png");
    std::thread::sleep(Duration::from_millis(50));
    let began = Instant::now();
    reload(&mut n);
    assert_eq!(asked_of(&fake), (0, 1));
    load(&mut n, &fake, 10);
    assert!(began.elapsed() < Duration::from_secs(5), "waits for nobody");
    assert_eq!(n.asked(), 1);
    n.cut();
    while n.script.told().runs.pop().is_some() {}
    reload(&mut n);
    reload(&mut n);
    assert_eq!(
        (asked_of(&fake), n.status().as_str()),
        ((0, 0), NO_CONNECTION)
    );
    n.worker.turn();
    assert!(!n.script.told().runs.is_empty(), "the link tries at once");
    n.back();
    n.fx.drv.idle(&mut n.fx.b, 10);
    assert_eq!(asked_of(&fake), (0, 1), "all answered, but asked for");
    load(&mut n, &fake, 10);
    assert_eq!(n.asked(), 1);
}

/// A preview of a page, cut off and back, then handed over: loaded again once as the viewer's is,
/// its session the preview's again.
#[test]
fn nt_a_previewed_page_comes_back() {
    let (mut n, fake) = paged(view::Mode::Preview);
    n.fx.select("index.html");
    load(&mut n, &fake, 2);
    fake.take(0);
    n.cut();
    assert!(answer(&fake, 0, ask(&fake, "3.png")).2.is_some());
    n.fx.drv.idle(&mut n.fx.b, 5);
    n.back();
    n.until("loaded again", |_| count(&fake.calls(0), &Did::Reload) == 1);
    load(&mut n, &fake, 10);
    assert_eq!((asked_of(&fake), n.asked(), fake.views()), ((0, 1), 1, 1));
    n.fx.key(Key::Enter);
    n.fx.settle();
    n.cut();
    n.back();
    n.fx.drv.idle(&mut n.fx.b, 10);
    ok(&fake, "3.png");
    let calls = fake.calls(0);
    assert_eq!((count(&calls, &Did::Reload), fake.views()), (0, 1));
    assert_eq!(n.asked(), 1);
}

/// A page hidden behind its bytes is told of nothing; shown again it catches up: one that missed
/// a file while it was hidden is loaded again, one that has all of it is not.
#[test]
fn nt_a_hidden_page_catches_up_when_it_is_shown() {
    let (mut n, fake) = paged(view::Mode::Dual);
    enter(&mut n, &fake);
    for missed in [false, true] {
        n.digit(2);
        n.fx.settle();
        n.cut();
        if missed {
            assert!(answer(&fake, 0, ask(&fake, "3.png")).2.is_some());
        }
        n.back();
        n.fx.drv.idle(&mut n.fx.b, 5);
        assert_eq!(asked_of(&fake), (0, 0), "hidden");
        n.digit(1);
        n.fx.drv.idle(&mut n.fx.b, 5);
        assert_eq!(
            (asked_of(&fake), fake.views()),
            ((0, usize::from(missed)), 1)
        );
        load(&mut n, &fake, 10);
        n.asked.store(0, Ordering::SeqCst);
    }
}

/// Esc leaves a page at once while the host is away, or while its new session is being made: it
/// stays closed, and leaves no session.
#[test]
fn nt_a_page_closed_while_down_or_during_a_retry() {
    for retrying in [false, true] {
        let (mut n, fake) = paged(view::Mode::Dual);
        enter(&mut n, &fake);
        n.cut();
        answer(&fake, 0, ask(&fake, "3.png"));
        if retrying {
            n.back();
            n.until("loaded again", |_| count(&fake.calls(0), &Did::Reload) == 1);
            ask(&fake, "index.html");
        }
        n.fx.key(Key::Escape);
        assert!(n.fx.b.viewer.is_none());
        assert_eq!(count(&fake.calls(0), &Did::Close), 1);
        if !retrying {
            n.back();
        }
        n.fx.drv.idle(&mut n.fx.b, 5);
        n.fx.settle();
        assert!(n.fx.b.viewer.is_none());
        let live = n.meter.clone();
        n.until("no session of its own", |_| {
            live.live.load(Ordering::SeqCst) == 0
        });
        assert_eq!(fake.views(), 1);
    }
}

/// The page's window gone while the host is away, as the terminal's switch takes it down: the one
/// made in the next window waits for the host, and comes with it, over one session.
#[test]
fn nt_a_page_made_again_in_another_window_waits_for_the_host() {
    for unanswered in [false, true] {
        let (mut n, fake) = paged(view::Mode::Dual);
        enter(&mut n, &fake);
        n.cut();
        if unanswered {
            answer(&fake, 0, ask(&fake, "3.png"));
        }
        crate::gui::web::teardown(&n.fx.drv.ctx);
        n.fx.drv = Driver::new(1000.0, 700.0);
        for _ in 0..20 {
            n.fx.drv.idle(&mut n.fx.b, 1);
            std::thread::sleep(Duration::from_millis(5));
        }
        // (A session given back before its loss was noticed serves the next view: it says so.)
        let made = fake.views() == 2;
        if made {
            let id = fake.request(1, &fake.host(1).url("index.html"), None);
            assert!(answer(&fake, 1, id).2.is_some());
        }
        n.back();
        n.until("asked for", |_| {
            fake.views() == 2 && loads(&fake.calls(1)).len() == 1 + usize::from(made)
        });
        let id = fake.request(1, &fake.host(1).url("index.html"), None);
        assert_eq!(answer(&fake, 1, id).2, None, "unanswered: {unanswered}");
        assert_eq!((n.asked(), count(&fake.calls(1), &Did::Reload)), (1, 0));
    }
}

/// The page's window gone for as long as the host was, a viewer's and a preview's: what its server
/// had, given back meanwhile or still hanging on the old session, is not waited for nor served
/// from. The page is there in the next window over a session of its own.
#[test]
fn nt_a_page_whose_window_was_gone_with_the_host() {
    for (mode, hanging) in [
        (view::Mode::Dual, false),
        (view::Mode::Dual, true),
        (view::Mode::Preview, false),
        (view::Mode::Preview, true),
    ] {
        let (mut n, fake) = paged(mode);
        match mode {
            view::Mode::Preview => {
                n.fx.select("index.html");
                load(&mut n, &fake, 10);
                n.asked.store(0, Ordering::SeqCst);
            }
            _ => enter(&mut n, &fake),
        }
        n.meter.silence();
        if hanging {
            ask(&fake, "3.png");
            n.hangs();
        }
        crate::gui::web::teardown(&n.fx.drv.ctx);
        n.script.cut();
        n.script.told().master = None;
        n.worker.turn();
        n.back();
        n.fx.drv = Driver::new(1000.0, 700.0);
        n.until("made again", |_| fake.views() == 2);
        let id = fake.request(1, &fake.host(1).url("index.html"), None);
        assert_eq!(answer(&fake, 1, id).2, None, "{mode:?}, hanging: {hanging}");
        assert_eq!(n.asked(), 1, "{mode:?}, hanging: {hanging}");
        // The old one ends at last: nobody hears of it.
        n.meter.lose();
        n.fx.drv.idle(&mut n.fx.b, 5);
        std::thread::sleep(Duration::from_millis(50));
        n.fx.drv.idle(&mut n.fx.b, 5);
        assert_eq!(n.asked(), 1);
        assert_eq!(count(&fake.calls(1), &Did::Reload), 0);
    }
}
