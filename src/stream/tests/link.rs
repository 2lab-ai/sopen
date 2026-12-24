//! 19 §3 on one stream: it follows its host's link ([`Source::follow`]), whose world and turns are
//! the test's ([`Script`]), as the window that shows it does on each pass.

use super::*;
use crate::remote::link::tests::{run, Host, Script};
use crate::remote::link::{Link as HostLink, Worker};

/// A followed stream of [`MIB`] bytes with block 0 on screen, and the host's link.
struct Followed {
    rig: Rig,
    script: Script,
    link: HostLink,
    worker: Worker<Script>,
    r: Reader,
}

/// A place never read before a test asks for it.
const AT: u64 = 9 * BLOCK + 1000;

fn followed() -> Followed {
    let mut f = opened();
    f.pass();
    f
}

/// One whose window has had no pass yet.
fn opened() -> Followed {
    let mut rig = rig(MIB, Link::gate());
    let mut r = rig.reader(ReaderKind::Interactive);
    rig.read(&mut r, 0, 480);
    rig.drain();
    let script = Script::new();
    let (link, worker) = HostLink::stepped(script.clone());
    Followed {
        rig,
        script,
        link,
        worker,
        r,
    }
}

impl Followed {
    /// A pass of the window, and what the engine does of it.
    fn pass(&mut self) {
        self.rig.source().follow(&self.link.watch());
        self.rig.engine.pump();
    }

    /// The stream's session is gone, and a read finds out.
    fn fail(&mut self) {
        self.rig.control.fault(self.rig.sent().len(), Fault::Lost);
        assert!(self.r.try_read(AT, 480).is_pending());
        self.rig.drain();
        assert!(
            matches!(self.rig.state(), State::Failed(_)),
            "{:?}",
            self.rig.state()
        );
    }

    /// The host is gone, and the link knows.
    fn cut(&mut self) {
        self.script.cut();
        self.script.told().master = None;
        self.worker.turn();
        *self.rig.down.lock().unwrap() = Some("ssh: connect to host: no route".into());
    }

    /// The host answers again, and the link is up.
    fn back(&mut self) {
        *self.rig.down.lock().unwrap() = None;
        self.script.told().host = Host::Answers;
        run(&self.script, &mut self.worker, 60);
    }

    fn shows(&mut self, off: u64) {
        let got = self.rig.read(&mut self.r, off, 480);
        assert!(got[..] == pattern(off, 480)[..], "at {off}");
    }
}

/// While the host is away nothing connects to it: not for a key, nor for a worker that asks and
/// asks (an image still loading), and the reason stays what it was. Back, the stream connects
/// once, however often its window passes and whoever else asked; the same file is live with its
/// cache.
#[test]
fn nv_a_failed_stream_comes_back_once_with_its_host() {
    let mut f = followed();
    f.fail();
    let reason = f.rig.state().status();
    f.cut();
    for _ in 0..5 {
        f.pass();
        f.rig.source().retry();
        assert!(f.r.try_read(AT, 480).is_ready());
        f.rig.engine.pump();
        f.rig.advance(2 * RETRY_EVERY);
    }
    assert_eq!(f.rig.reopens(), 0, "nothing connects while it is away");
    assert_eq!(f.rig.state().status(), reason);
    let cached = f.rig.source().core().cache.len();
    f.back();
    assert_eq!(
        f.rig.reopens(),
        0,
        "a hidden window's stream waits for a pass"
    );
    f.rig.source().retry();
    for _ in 0..3 {
        f.pass();
    }
    assert_eq!((f.rig.reopens(), f.rig.state()), (1, State::Live));
    assert_eq!(f.rig.source().core().cache.len(), cached, "with its cache");
    f.shows(AT);
    f.shows(0);
    f.pass();
    assert_eq!(f.rig.reopens(), 1);
}

/// A key's own retry, refused just before the link came back, does not take the link's: that one
/// is not held to one a second.
#[test]
fn nv_the_links_retry_is_not_a_keys() {
    let mut f = followed();
    f.fail();
    *f.rig.down.lock().unwrap() = Some("ssh: connect to host: no route".into());
    f.rig.source().retry();
    f.rig.engine.pump();
    assert_eq!(f.rig.reopens(), 1, "refused");
    f.cut();
    f.back();
    f.pass();
    assert_eq!((f.rig.reopens(), f.rig.state()), (2, State::Live));
}

/// What became of the file meanwhile: changed or grown, it is `Changed` as after any retry, and a
/// reload then reads what is there; removed, the stream says so and is not asked again by the
/// next loss — the host answered — but by a key.
#[test]
fn nv_a_file_changed_meanwhile_is_changed_and_one_removed_is_said_so() {
    for grown in [false, true] {
        let mut f = followed();
        f.fail();
        f.cut();
        f.rig.control.change(match grown {
            true => Change::Truncate(2 * MIB),
            false => Change::Write {
                off: 0,
                bytes: vec![1; 8],
                same_second: false,
            },
        });
        f.back();
        f.pass();
        assert_eq!((f.rig.reopens(), f.rig.state()), (1, State::Changed));
        f.rig.source().request_reload();
        f.rig.engine.pump();
        assert_eq!(
            (f.rig.reopens(), f.rig.state()),
            (1, State::Live),
            "reloaded"
        );
    }
    let mut f = followed();
    let file = f.rig.control.file().unwrap();
    f.fail();
    f.cut();
    f.rig.control.change(Change::Remove);
    for _ in 0..2 {
        f.back();
        f.pass();
        assert_eq!(f.rig.reopens(), 1);
        let said = f.rig.state().status().unwrap();
        assert!(said.contains("no such file"), "{said}");
        f.cut();
    }
    f.rig.control.change(Change::Replace(file));
    f.back();
    f.pass();
    f.rig.advance(RETRY_EVERY);
    f.rig.source().retry();
    f.rig.engine.pump();
    assert_eq!((f.rig.reopens(), f.rig.state()), (2, State::Live));
}

/// A link gone silent and back over another network: the stream's session went with the old
/// master and nothing says so for half a minute. Told that the host is back it is given up once
/// nothing it asked was answered for five seconds, from when the silence began. One that answers
/// is kept.
#[test]
fn nv_a_live_stream_on_a_silent_session_moves_to_a_new_one() {
    for (silent_for, waits) in [(6, 0), (1, 4)] {
        let mut f = followed();
        f.rig.control.set_link(|l| l.latency = TWO_S * 30);
        assert!(f.r.try_read(AT, 480).is_pending());
        f.rig.engine.pump();
        f.rig.run_for(Duration::from_secs(silent_for));
        f.rig.control.set_link(|l| *l = Link::gate());
        f.cut();
        f.back();
        assert_eq!(f.rig.state(), State::Live, "nothing says so");
        let from = f.rig.control.elapsed();
        f.pass();
        while f.rig.reopens() == 0 {
            let waited = f.rig.control.elapsed() - from;
            assert!(waited < Duration::from_secs(waits + 1), "{waited:?}");
            f.rig.run_for(Duration::from_millis(100));
        }
        assert_eq!(f.rig.state(), State::Live);
        f.shows(AT);
        assert_eq!(f.rig.reopens(), 1);
    }
    // Hidden, too: it is asked though it does not poll.
    for visible in [true, false] {
        let mut f = followed();
        f.rig.source().set_visible(visible);
        f.cut();
        f.back();
        f.pass();
        f.rig.run_for(TWO_S * 5);
        f.pass();
        assert_eq!((f.rig.reopens(), f.rig.state()), (0, State::Live), "kept");
    }
}

/// A file opened once the host is back from an earlier loss, over a slow way: its session is of
/// now, and is not given up for a first answer that takes longer than five seconds.
#[test]
fn nv_a_stream_opened_after_a_loss_keeps_its_session() {
    let mut f = opened();
    f.cut();
    f.back();
    f.rig.control.set_link(|l| l.latency = TWO_S * 5);
    f.pass();
    assert!(f.r.try_read(AT, 480).is_pending());
    f.rig.engine.pump();
    f.rig.run_for(TWO_S * 4);
    f.pass();
    assert_eq!((f.rig.reopens(), f.rig.state()), (0, State::Live));
    f.shows(AT);
    assert_eq!(f.rig.reopens(), 0);
}

/// A stream that lost its own session on a link that is up: the loss is told to the link, whose
/// look finds the host there, wakes the window, and the stream connects once. A connection that
/// answers nothing either is not followed by another — until a key, or the next loss of the link.
#[test]
fn nv_a_stream_that_lost_its_own_session_connects_once() {
    let mut f = followed();
    let woken = Arc::new(AtomicUsize::new(0));
    let count = woken.clone();
    f.link.wake_with(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    f.fail();
    f.pass();
    assert_eq!(f.rig.reopens(), 0, "the host was not looked at since");
    f.script.told().reports += 1;
    run(&f.script, &mut f.worker, 4);
    assert_eq!(woken.load(Ordering::SeqCst), 1, "a pass for it");
    f.pass();
    assert_eq!((f.rig.reopens(), f.rig.state()), (1, State::Live));
    f.shows(AT);
    // Again, and this time the file gives nothing: one connection, not one after another.
    f.rig.control.fault(f.rig.sent().len(), Fault::Lost);
    assert!(f.r.try_read(AT + 3 * BLOCK, 480).is_pending());
    f.rig.drain();
    *f.rig.down.lock().unwrap() = Some("no reply from the server in 30s".into());
    for _ in 0..5 {
        f.script.told().reports += 1;
        run(&f.script, &mut f.worker, 4);
        f.pass();
        f.rig.advance(2 * RETRY_EVERY);
    }
    assert_eq!(f.rig.reopens(), 2, "one, for nothing");
    f.cut();
    f.back();
    f.pass();
    assert_eq!((f.rig.reopens(), f.rig.state()), (3, State::Live));
}

/// Cmd/Ctrl+R on a stream that said `Changed` before the loss: its transport is dead, and the
/// reload goes over a new one. A save's own reload cut by the loss leaves the stream `Failed`; once
/// the host is back the saved file is the one it reads, not a change.
#[test]
fn nv_a_reload_after_the_loss_goes_over_a_new_connection() {
    let mut f = followed();
    f.rig.control.change(Change::Truncate(MIB / 2));
    assert!(f.r.try_read(AT, 480).is_pending());
    f.rig.drain();
    assert_eq!(f.rig.state(), State::Changed);
    f.cut();
    f.back();
    f.pass();
    f.rig.source().request_reload();
    f.rig.engine.pump();
    assert_eq!((f.rig.reopens(), f.rig.state()), (1, State::Live));

    let mut f = followed();
    f.fail();
    f.cut();
    f.rig.control.change(Change::Truncate(MIB / 2));
    let saved = f.rig.control.file().unwrap().stat();
    let saved = Fingerprint {
        size: saved.size,
        mtime: saved.mtime,
        sha256: None,
    };
    let source = f.rig.source().clone();
    let saving = std::thread::spawn(move || source.reload_saved(saved));
    while !saving.is_finished() {
        f.rig.engine.pump();
        std::thread::yield_now();
    }
    let refused = format!("{:#}", saving.join().unwrap().unwrap_err());
    assert_eq!((refused.as_str(), f.rig.reopens()), ("no connection", 0));
    f.back();
    f.pass();
    assert_eq!((f.rig.reopens(), f.rig.state()), (1, State::Live));
    f.r.renew();
    f.shows(1000);
}
