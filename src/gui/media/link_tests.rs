//! 19 §3 in the media window: what the loss of its host cut off — a paused frame, the playback, a
//! sound's waveform — goes on by itself once the stream is back, and the picture stays meanwhile.
//! The host's files are this machine's over sessions the test loses ([`Meter::lose`]); the link's
//! turns are the test's. Nothing plays aloud ([`Sink::Null`]).

use super::fixtures::{bounded, make, tools};
use super::*;
use crate::gui::testkit::{command, Driver, Meter, HANG};
use crate::gui::Window as _;
use crate::remote::link::tests::{run, Host, Script};
use crate::remote::link::{Link, Worker};
use crate::remote::{LocalFs, RemoteFs};

/// A media window on a file of host `box`, whose browser keeps the link.
struct Far {
    win: MediaWindow,
    drv: Driver,
    source: Source,
    meter: Arc<Meter>,
    refused: Arc<AtomicBool>,
    script: Script,
    worker: Worker<Script>,
    link: Link,
}

fn far(path: &Path, dir: &Path) -> Far {
    let abs = path.to_str().unwrap().to_string();
    let refused = Arc::new(AtomicBool::new(false));
    let meter = Meter::new(u64::MAX, u64::MAX);
    let no = refused.clone();
    let connect = meter.connect(move || match no.load(SeqCst) {
        true => anyhow::bail!("ssh: connect to host box port 22: no route"),
        false => Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>),
    });
    let opening = crate::stream::Opening {
        label: format!("box:{abs}"),
        began: Instant::now(),
        sniff: 0,
    };
    let wake: crate::stream::Waker = Arc::new(|| {});
    let conn = connect().unwrap();
    let opened = crate::gui::streamed::open(conn, &abs, opening, Some(connect), wake, None);
    let source = opened.ok().expect("a stream").source;
    let name = path.file_name().unwrap().to_str().unwrap();
    let media = Media::stream(source.clone(), name, name).unwrap();
    let mut fs = LocalFs::new();
    let at = fs.stat(&abs).unwrap();
    let origin = Origin::new(Box::new(fs), None, Some("box".into()), abs, at);
    let mut win = MediaWindow::new(
        media,
        MediaFile::new(origin, &dir.join("cache")),
        dir.join("work"),
        Marks::default(),
        Selection::default(),
        Vec::new(),
    );
    win.sink = Sink::Null;
    win.unplanned = true;
    let script = Script::new();
    let (link, worker) = Link::stepped(script.clone());
    Far {
        win,
        drv: Driver::new(900.0, 560.0),
        source,
        meter,
        refused,
        script,
        worker,
        link,
    }
}

impl Far {
    fn until(&mut self, what: &str, done: impl Fn(&MediaWindow) -> bool) {
        let began = Instant::now();
        while !done(&self.win) {
            if began.elapsed() > HANG {
                let check = self
                    .win
                    .pass
                    .as_ref()
                    .map(|p| (p.ended(), p.done.load(SeqCst)));
                let (said, stream) = (&self.win.status.text, self.source.state());
                panic!("{what}: {said:?}; {stream:?}; the check: {check:?}");
            }
            self.win.follow(&self.link.watch());
            self.drv.idle(&mut self.win, 1);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The host is gone, and the link knows.
    fn cut(&mut self) {
        self.refused.store(true, SeqCst);
        self.meter.lose();
        self.script.cut();
        self.script.told().master = None;
        self.worker.turn();
        self.until("the loss seen", |_| true);
    }

    fn back(&mut self) {
        self.refused.store(false, SeqCst);
        self.script.told().host = Host::Answers;
        run(&self.script, &mut self.worker, 60);
    }

    fn click(&mut self, f: f32) {
        let r = self.win.timeline_rect.expect("the timeline is drawn");
        let at = egui::pos2(r.left() + f * r.width(), r.center().y);
        self.drv.click(&mut self.win, at);
    }
}

/// A minute of 320×240 at 10 fps with a tone: about 8 MB, so no far place is in a small cache.
fn minute(tools: &Tools, path: &Path) {
    let args = "-f lavfi -i testsrc2=size=320x240:rate=10:duration=60 -f lavfi -i \
                sine=frequency=440:sample_rate=48000:duration=60 -c:v mpeg4 -b:v 1M -g 10 -c:a aac";
    make(tools, &args.split(' ').collect::<Vec<_>>(), path);
}

/// Paused: a place asked for while the host is gone gives no frame — the picture on screen
/// stays, the status row says why, nothing connects. The host back, the frame there comes by
/// itself, the reason goes, and it is still paused.
#[test]
fn nv_a_paused_frame_cut_off_comes_once_the_host_is_back() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("v.mp4");
        minute(&tools, &path);
        let mut f = far(&path, dir.path());
        f.until("the first frame", |w| {
            w.frame_ready() && w.planning.is_none()
        });
        f.source.bound_cache(2);
        f.cut();
        let connects = f.meter.connects.load(SeqCst);
        f.click(0.8);
        f.until("the reason", |w| w.lost.is_some());
        assert_eq!(f.win.lost.as_ref(), Some(&f.win.status.text));
        assert!(f.win.status.error && !f.win.frame_ready());
        assert_eq!(f.drv.pictures().len(), 1, "the picture stays");
        assert!(f.win.failure().is_none(), "nor is the window closed");
        f.back();
        assert_eq!(f.meter.connects.load(SeqCst), connects);
        f.until("its frame", |w| w.frame_ready());
        assert_eq!(f.win.status.text, "", "the reason went");
        assert!(f.win.player.is_none(), "paused stays paused");
        assert_eq!(f.meter.connects.load(SeqCst), connects + 1);
    });
}

/// A place asked for while the host was gone, in a file that is another one by the time it is
/// back: the row says that, not the loss.
#[test]
fn nv_a_file_changed_meanwhile_is_what_the_row_says() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("v.mp4");
        minute(&tools, &path);
        let mut f = far(&path, dir.path());
        f.until("the first frame", |w| {
            w.frame_ready() && w.planning.is_none()
        });
        f.source.bound_cache(2);
        f.cut();
        f.click(0.8);
        f.until("the reason", |w| w.lost.is_some());
        std::fs::write(&path, "another file").unwrap();
        f.back();
        f.until("what became of it", |w| w.lost.is_none());
        let said = &f.win.status.text;
        assert!(said.contains("changed on the remote"), "{said}");
    });
}

/// The check of the file for a Save (07 §4.5), cut off by the loss: a Save meanwhile is refused for
/// that, not as if the file had changed, and the check is made again once the host is back.
#[test]
fn nv_a_check_cut_off_is_made_again() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("v.mp4");
        minute(&tools, &path);
        let mut f = far(&path, dir.path());
        f.until("the first frame", |w| {
            w.frame_ready() && w.planning.is_none()
        });
        f.until("the plan", |w| !w.unplanned && w.planning.is_none());
        f.source.bound_cache(2);
        let r = f.win.timeline_rect.expect("the timeline is drawn");
        let at = |x: f32| egui::pos2(r.left() + x * r.width(), r.center().y);
        let (from, to) = (at(0.25), at(0.5));
        f.drv
            .drag(&mut f.win, egui::PointerButton::Primary, from, to);
        f.until("the frame there", |w| w.frame_ready());
        // A megabyte into the check, which the first edit starts.
        f.refused.store(true, SeqCst);
        let had = f.meter.stream_bytes.load(SeqCst);
        f.meter.lose_at(had + (1 << 20));
        f.drv
            .key(&mut f.win, egui::Key::Delete, egui::Modifiers::NONE);
        assert!(f.win.unsaved());
        let ended = |w: &MediaWindow| w.pass.as_ref().and_then(|p| p.ended());
        f.until("the check cut off", |w| matches!(ended(w), Some(Err(_))));
        f.cut();
        f.drv.key(&mut f.win, egui::Key::S, command(false));
        f.until("the Save refused", |w| w.save.is_none());
        let said = f.win.status.text.clone();
        assert!(!said.contains("changed"), "{said}");
        f.back();
        f.until("the check", |w| w.evidence_known());
        let whole = journal::sha256(&std::fs::read(&path).unwrap());
        assert_eq!(ended(&f.win), Some(Ok(file::Evidence::Whole(whole))));
        assert!(f.win.unsaved(), "the edit is kept, nothing sent");
        assert_eq!(f.win.saves_landed, 0);
    });
}

/// Playing: the loss stops it, the row says so, and it goes on from there once the host is back —
/// but not where the playhead was moved meanwhile, which is the owner's place now.
#[test]
fn nv_a_playback_cut_off_goes_on_from_its_place() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("v.mp4");
        minute(&tools, &path);
        for moved in [false, true] {
            let mut f = far(&path, dir.path());
            f.until("the first frame", |w| {
                w.frame_ready() && w.planning.is_none()
            });
            f.source.bound_cache(2);
            f.drv
                .key(&mut f.win, egui::Key::Space, egui::Modifiers::NONE);
            f.until("a second of it", |w| w.marks.t > 1.0);
            f.cut();
            f.until("it stopped", |w| w.player.is_none());
            let said = f.win.status.text.clone();
            assert!(said.starts_with("playback stopped: "), "{said}");
            let at = f.win.marks.t;
            assert!((1.0..50.0).contains(&at), "{at}");
            if moved {
                f.click(0.9);
            }
            let place = f.win.marks.t;
            f.back();
            match moved {
                false => f.until("it goes on", |w| w.player.is_some() && w.marks.t > at + 0.3),
                true => f.until("the frame there", |w| w.frame_ready()),
            }
            assert_eq!(f.win.player.is_some(), !moved);
            assert!(!moved || f.win.marks.t == place);
            assert_eq!(f.win.status.text, "", "the reason went");
        }
    });
}

/// Whether the paused frame's decoder has nothing to do and nothing to say.
fn idle(w: &MediaWindow) -> bool {
    let scrub = w.scrub.as_ref().unwrap();
    let asks = scrub.req.0.lock().unwrap();
    let running = scrub.running.lock().unwrap().is_some();
    asks.is_none() && !running && scrub.result.lock().unwrap().frame.is_none()
}

/// A playback of `path` that the loss of the host has stopped, `held` before the paused frame there
/// has its answer.
fn stopped(path: &Path, dir: &Path, held: bool) -> Far {
    let mut f = far(path, dir);
    f.until("the first frame", |w| {
        w.frame_ready() && w.planning.is_none()
    });
    f.source.bound_cache(2);
    f.drv
        .key(&mut f.win, egui::Key::Space, egui::Modifiers::NONE);
    f.until("a second of it", |w| w.marks.t > 1.0);
    f.win.scrub.as_ref().unwrap().gate.on.store(held, SeqCst);
    // What is cached is no way round the loss.
    f.source.bound_cache(0);
    f.cut();
    f.until("it stopped", |w| w.player.is_none());
    assert!(f.win.status.text.starts_with("playback stopped: "));
    f
}

/// The host is back, and the frame asked for on the new session, before a decode that the loss cut
/// off has said so — the one of the place the playhead `left`, or of the very place asked for
/// again: that is the old session's failure still. The frame comes, and no reason stays.
fn a_late_failure(left: bool) {
    bounded(240, move |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("v.mp4");
        minute(&tools, &path);
        let mut f = stopped(&path, dir.path(), left);
        let gate = f.win.scrub.as_ref().unwrap().gate.clone();
        if !left {
            f.until("its decode's answer", idle);
            gate.on.store(true, SeqCst);
            f.click(0.9);
        }
        f.until("a decode held", |_| gate.at.load(SeqCst));
        if left {
            f.click(0.9);
        }
        f.back();
        f.source.bound_cache(2);
        f.until("asked again", |w| {
            w.session().is_some() && w.began_on.frame == w.session()
        });
        gate.on.store(false, SeqCst);
        f.until("the frame there", |w| w.frame_ready() && idle(w));
        assert_eq!(f.win.status.text, "", "the reason went");
        assert!(f.win.player.is_none());
    });
}

#[test]
fn nv_a_late_failure_of_the_place_left_is_the_old_sessions() {
    a_late_failure(true);
}

#[test]
fn nv_a_late_failure_of_the_place_asked_again_is_the_old_sessions() {
    a_late_failure(false);
}

/// A silent link: a paused frame is not found in its time, on a session that seems live. Once the
/// host is back it is asked for again, once.
#[test]
fn nv_a_frame_not_found_in_its_time_is_asked_again() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("v.mp4");
        minute(&tools, &path);
        let mut f = far(&path, dir.path());
        f.until("the first frame", |w| {
            w.frame_ready() && w.planning.is_none() && idle(w)
        });
        f.source.bound_cache(2);
        let gate = f.win.scrub.as_ref().unwrap().gate.clone();
        gate.on.store(true, SeqCst);
        f.click(0.8);
        f.until("its decode held", |_| gate.at.load(SeqCst));
        // Its budget's words, in place of the answer it holds.
        let scrub = f.win.scrub.as_ref().unwrap();
        let why = "no frame here: finding it took longer than 5 s";
        let n = scrub.asked.load(SeqCst);
        assert!(scrub.result.lock().unwrap().give(n, Err(why.into())));
        gate.on.store(false, SeqCst);
        f.until("what it said", |w| w.status.text == why && idle(w));
        // Its picture is not kept, as the decode's that ran out of time is not.
        f.win.scrub.as_ref().unwrap().cache.lock().unwrap().clear();
        f.cut();
        assert_eq!(f.win.status.text, why);
        f.back();
        f.until("the frame there", |w| w.frame_ready());
        assert_eq!(f.win.status.text, "", "what it said went");
        let asked = f.win.scrub.as_ref().unwrap().asked.load(SeqCst);
        assert_eq!(asked, n + 1, "once");
    });
}

/// The frame where the playback stopped comes while the host is away — its bytes were cached: the
/// playback is still owed, the row still says why, and it goes on once the host is back. Not from
/// a place the owner went to meanwhile, whose frame ends it.
#[test]
fn nv_a_frame_before_the_return_leaves_the_playback_owed() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("v.mp4");
        minute(&tools, &path);
        for moved in [false, true] {
            let mut f = stopped(&path, dir.path(), false);
            f.until("its decode's answer", idle);
            if moved {
                f.click(0.9);
                f.until("that place's answer", idle);
            }
            let (at, key) = f.win.want.unwrap();
            let rgba = Arc::new(vec![9; f.win.shown_rgba.len()]);
            let scrub = f.win.scrub.as_ref().unwrap();
            let n = scrub.asked.fetch_add(1, SeqCst) + 1;
            let frame = Scrubbed { t: at, key, rgba };
            assert!(scrub.result.lock().unwrap().give(n, Ok(frame)));
            f.until("the frame there", |w| w.frame_ready());
            let said = f.win.status.text.clone();
            f.back();
            f.source.bound_cache(2);
            if moved {
                f.until("live", |w| w.session().is_some());
                f.until("nothing", idle);
                assert!(f.win.player.is_none() && f.win.marks.t == at);
            } else {
                f.until("it goes on", |w| w.player.is_some() && w.marks.t > at + 0.3);
            }
            assert_eq!(f.win.status.text, "", "moved {moved}: the reason went");
            assert_eq!(said.is_empty(), moved, "meanwhile: {said}");
        }
    });
}

/// A sound whose waveform was being read: what was drawn stays with the reason over it, and the
/// rest is read once the host is back, from there on.
#[test]
fn nv_a_waveform_cut_off_is_read_on() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("s.wav");
        super::fixtures::long_sound(&tools, &path);
        let size = std::fs::metadata(&path).unwrap().len();
        let mut f = far(&path, dir.path());
        f.refused.store(true, SeqCst);
        let probed = f.meter.stream_bytes.load(SeqCst);
        f.meter.lose_at((size + probed) / 2);
        let of = |w: &MediaWindow, is: fn(&wave::Source) -> bool| {
            let wave = w.wave.as_ref();
            wave.is_some_and(|wave| wave.peaks.lock().unwrap().as_ref().is_some_and(is))
        };
        f.until("the reason", |w| of(w, |p| p.error.is_some()));
        assert!(of(&f.win, |p| p.read > 0.0 && !p.complete), "part of it");
        f.cut();
        let received = f.meter.stream_bytes.load(SeqCst);
        f.back();
        f.until("all of it", |w| of(w, |p| p.complete));
        assert!(of(&f.win, |p| p.error.is_none()));
        let again = f.meter.stream_bytes.load(SeqCst) - received;
        assert!(again < size * 3 / 4, "{again} of {size} read again");
    });
}

/// A waveform's decode of the old session that says so only once the host is back: its slot and its
/// session are its own, so it is read on as one that said it before.
#[test]
fn nv_a_waveforms_late_failure_is_read_on() {
    bounded(240, |t| {
        let Some(tools) = tools() else { return };
        let dir = t.tmp();
        let path = dir.path().join("s.wav");
        super::fixtures::tone(&tools, &path, 20);
        let mut f = far(&path, dir.path());
        let whole = |w: &MediaWindow| {
            let peaks = w.wave.as_ref().map(|wave| wave.peaks.lock().unwrap());
            peaks.is_some_and(|p| p.as_ref().is_some_and(|p| p.complete))
        };
        f.until("the waveform", whole);
        f.cut();
        f.back();
        f.until("live", |w| w.session() == Some(2));
        assert_eq!(f.win.began_on.wave, Some(1));
        {
            let mut peaks = f.win.wave.as_ref().unwrap().peaks.lock().unwrap();
            let p = peaks.as_mut().unwrap();
            (p.complete, p.read) = (false, 10.0);
            p.error = Some("the session was lost".into());
        }
        f.until("read on", whole);
        assert_eq!(f.win.began_on.wave, Some(2));
    });
}
