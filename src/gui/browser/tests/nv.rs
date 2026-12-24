//! 19 §3 on the preview, an open viewer and the git panel: what each shows while the host does not
//! answer, and that it comes back by itself, once, where it was. The host's files are this
//! machine's over sessions the test loses ([`Meter::lose`]); the link's world is the test's
//! ([`Script`]) and its turns are run by hand.

use super::s2::{small, Gx};
use super::*;
use crate::git::history::fixture;
use crate::git::runner::{GitRunner, ShellGit};
use crate::gui::testkit::{command, HANG};
use crate::remote::link::tests::{run, Host, Script};
use crate::remote::link::{Link, Worker};

/// The browser on host `box`, its connections metered, lost and refused as the test says.
struct Net {
    fx: Fx,
    meter: Arc<Meter>,
    /// Connections asked for, refused ones too, and whether they are refused.
    asked: Arc<AtomicU64>,
    refused: Arc<AtomicBool>,
    /// They are refused by themselves from the one so numbered on.
    refused_from: Arc<AtomicU64>,
    /// A connection made while this is set stops there ([`Gated`]).
    gate: Arc<Mutex<Option<(Gate, &'static str)>>>,
    script: Script,
    worker: Worker<Script>,
}

const NO_CONNECTION: &str = "box: no connection, trying again";

fn net(mode: view::Mode, files: &[(&str, &[u8])]) -> Net {
    let meter = Meter::new(u64::MAX, u64::MAX);
    let (asked, refused) = (Arc::<AtomicU64>::default(), Arc::<AtomicBool>::default());
    let gate = Arc::<Mutex<Option<(Gate, &'static str)>>>::default();
    let refused_from = Arc::new(AtomicU64::new(u64::MAX));
    let (count, no, at) = (asked.clone(), refused.clone(), gate.clone());
    let from = refused_from.clone();
    let connect = meter.connect(move || {
        let n = count.fetch_add(1, Ordering::SeqCst);
        if no.load(Ordering::SeqCst) || n >= from.load(Ordering::SeqCst) {
            anyhow::bail!("ssh: connect to host box port 22: no route");
        }
        let at = at.lock().unwrap().clone();
        Ok(match at {
            Some((gate, at)) => Box::new(Gated {
                fs: LocalFs::new(),
                gate,
                at,
            }) as Box<dyn RemoteFs + Send>,
            None => Box::new(LocalFs::new()),
        })
    });
    let mut fx = fixture_with(Some("box"), connect, None);
    for (name, bytes) in files {
        std::fs::write(format!("{}/{name}", fx.root), bytes).unwrap();
    }
    fx.b.mode = mode;
    let root = fx.root.clone();
    fx.b.list(None, root, None, None);
    fx.settle();
    let script = Script::new();
    let (link, worker) = Link::stepped(script.clone());
    fx.b.set_link(link);
    fx.drv.idle(&mut fx.b, 1);
    Net {
        fx,
        meter,
        asked,
        refused,
        refused_from,
        gate,
        script,
        worker,
    }
}

impl Net {
    /// The host is gone: nothing on it answers, and nothing connects.
    fn lose(&mut self) {
        self.refused.store(true, Ordering::SeqCst);
        self.meter.lose();
    }

    /// [`Net::lose`], and the link knows; the window has seen it.
    fn cut(&mut self) {
        self.lose();
        self.script.cut();
        self.script.told().master = None;
        self.worker.turn();
        self.fx.drv.idle(&mut self.fx.b, 1);
        assert_eq!(self.status(), NO_CONNECTION);
        self.asked.store(0, Ordering::SeqCst);
    }

    /// The host answers again, and the link is up; the window has not seen it.
    fn back(&mut self) {
        assert_eq!(self.asked(), 0, "nothing asks a host that is away");
        self.refused.store(false, Ordering::SeqCst);
        self.refused_from.store(u64::MAX, Ordering::SeqCst);
        self.script.told().host = Host::Answers;
        run(&self.script, &mut self.worker, 60);
    }

    /// Enter on `name`, whose session goes once `bytes` of it have come, and no other is made.
    fn open_until(&mut self, name: &str, bytes: u64) {
        self.asked.store(0, Ordering::SeqCst);
        self.refused_from.store(1, Ordering::SeqCst);
        self.meter.lose_at(bytes);
        self.fx.select(name);
        self.fx.key(Key::Enter);
    }

    fn asked(&self) -> u64 {
        self.asked.load(Ordering::SeqCst)
    }

    fn status(&self) -> String {
        self.fx.b.status_line().text
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Fx) -> bool) {
        let began = std::time::Instant::now();
        while !done(&self.fx) {
            if began.elapsed() > HANG {
                let source = self
                    .fx
                    .b
                    .viewer
                    .as_ref()
                    .and_then(|v| v.views.kept_source());
                let state = source.map(|s| s.state());
                let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 700.0));
                let rows = self.fx.drv.column(window);
                let rows: Vec<_> = rows.into_iter().map(|(_, row)| row).collect();
                panic!("{what}: {:?} {state:?} {rows:#?}", self.status());
            }
            self.fx.drv.idle(&mut self.fx.b, 1);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[track_caller]
    fn until_shown(&mut self, text: &str) {
        self.until(text, |fx| shows(fx, text));
    }

    fn digit(&mut self, n: u8) {
        let key = [Key::Num0, Key::Num1, Key::Num2, Key::Num3][usize::from(n)];
        self.fx.drv.press_typed(&mut self.fx.b, key, &n.to_string());
        self.fx.drv.idle(&mut self.fx.b, 2);
    }

    /// The file's end in the viewer, by the key.
    fn end(&mut self) {
        self.fx.drv.key(&mut self.fx.b, Key::End, command(false));
    }
}

/// 24 MiB of numbered lines of 32 bytes: a reader at its start has not read its end.
fn lines() -> Vec<u8> {
    (0..24u32 << 15)
        .flat_map(|n| format!("line {n:09} of the long file\n").into_bytes())
        .collect()
}

const LAST: &str = "line 000786431";

/// What a lost session says, as the viewers' rows do.
const LOST: &str = "the session was lost";

/// Text and hex: the page stays with the reason on the row, whatever keys are pressed and with
/// nothing connecting; once the host is back the place they asked for is shown by itself over one
/// new session, the reason gone. An edit not saved is kept, and the file never written.
#[test]
fn nv_a_text_and_a_hex_viewer_come_back_where_they_were() {
    let bytes = lines();
    let mut n = net(view::Mode::Dual, &[("long.txt", &bytes)]);
    n.fx.open("long.txt");
    assert!(shows(&n.fx, "line 000000000"));
    n.cut();
    n.end();
    n.until_shown(LOST);
    for key in [Key::PageUp, Key::PageDown, Key::ArrowDown] {
        n.fx.key(key);
    }
    n.end();
    assert!(shows(&n.fx, "line 000000000"), "the page stays");
    assert_eq!(n.status(), NO_CONNECTION);
    n.back();
    n.until_shown(LAST);
    assert!(!shows(&n.fx, LOST), "the reason went");
    assert_eq!(n.asked(), 1, "one session");

    n.digit(2);
    n.fx.settle();
    n.fx.drv.key(&mut n.fx.b, Key::Home, command(false));
    n.until_shown("6C 69 6E 65");
    n.fx.key(Key::Enter);
    n.digit(0);
    n.digit(1);
    n.until_shown("01 69 6E 65");
    let source = n.fx.b.viewer.as_ref().unwrap().views.kept_source().unwrap();
    source.bound_cache(8);
    n.cut();
    n.end();
    n.until_shown(LOST);
    n.back();
    n.until("its last row, no reason", |fx| {
        shows(fx, "17FFFF0") && !shows(fx, "??") && !shows(fx, LOST)
    });
    assert_eq!(n.asked(), 1, "one session");
    n.fx.drv.key(&mut n.fx.b, Key::Home, command(false));
    n.until_shown("01 69 6E 65");
    let file = format!("{}/long.txt", n.fx.root);
    assert_eq!(std::fs::read(&file).unwrap()[0], b'l', "written by nobody");
    n.fx.key(Key::F5);
    n.until("a Save", |_| std::fs::read(&file).unwrap()[0] == 1);
}

/// A host that wants the person (19 §2): only a key that lists may ask it, so one in a viewer
/// connects nothing and tries nothing. Once the login is made the viewer goes on over it.
#[test]
fn nv_a_key_in_a_viewer_never_asks_for_a_login() {
    let bytes = lines();
    let mut n = net(view::Mode::Dual, &[("long.txt", &bytes)]);
    n.fx.open("long.txt");
    n.lose();
    n.script.told().host = Host::Asks;
    n.script.told().master = None;
    n.worker.turn();
    n.fx.drv.idle(&mut n.fx.b, 1);
    let wants = "box: ssh cannot ask here";
    assert!(n.status().starts_with(wants), "{}", n.status());
    n.asked.store(0, Ordering::SeqCst);
    let runs = n.script.told().runs.len();
    n.end();
    n.until_shown(LOST);
    for key in [Key::PageDown, Key::PageUp] {
        n.fx.key(key);
    }
    n.end();
    run(&n.script, &mut n.worker, 60);
    assert_eq!(n.script.told().runs.len(), runs, "the link tries nothing");
    assert!(n.status().starts_with(wants), "{}", n.status());
    n.script.told().master = Some((9, false));
    n.back();
    n.until_shown(LAST);
    assert_eq!(n.asked(), 1, "one session");
}

/// The file changed, or went, while the host was away: the viewer says so and keeps its page; a
/// reload shows what is there.
#[test]
fn nv_a_viewer_of_a_file_changed_or_gone_meanwhile_says_so() {
    let mut n = net(view::Mode::Dual, &[]);
    let file = format!("{}/notes.txt", n.fx.root);
    n.fx.open("notes.txt");
    n.cut();
    std::fs::write(&file, "longer notes than before\n").unwrap();
    n.back();
    n.until_shown("the file changed on the remote");
    assert!(shows(&n.fx, "plain notes"));
    n.fx.drv.key(&mut n.fx.b, Key::R, command(false));
    n.until_shown("longer notes than before");
    n.cut();
    std::fs::remove_file(&file).unwrap();
    n.back();
    n.until("said gone", |fx| {
        let source = fx.b.viewer.as_ref().unwrap().views.kept_source().unwrap();
        let said = source.state().status();
        said.is_some_and(|s| !s.contains(LOST) && shows(fx, "notes.txt"))
    });
    assert!(shows(&n.fx, "longer notes than before"));
}

/// An image cut off as it was read: its picture so far and the reason stay, and its loader, which
/// asks by itself, starts nothing while the host is away. Back, it is read on to its end.
#[test]
fn nv_an_image_still_loading_is_read_on() {
    let noise = |x: u32, y: u32| (x * 7919 + y * 104_729).wrapping_mul(2_654_435_761) >> 13;
    let picture = image::RgbImage::from_fn(1200, 900, |x, y| {
        let n = noise(x, y);
        image::Rgb([n as u8, (n >> 8) as u8, (n >> 3) as u8])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    assert!(png.len() > 2 << 20, "{}", png.len());
    let mut n = net(view::Mode::Dual, &[("noise.png", &png)]);
    n.open_until("noise.png", 1 << 20);
    // Its own retry says why it is refused, while the link does not know yet.
    let said = |fx: &Fx| shows(fx, LOST) || shows(fx, "no route");
    n.until("the reason", said);
    n.cut();
    std::thread::sleep(2 * crate::stream::RETRY_EVERY);
    n.fx.drv.idle(&mut n.fx.b, 2);
    assert!(said(&n.fx));
    n.back();
    n.until("the picture", |fx| fx.b.ready() && !said(fx));
    assert_eq!(n.asked(), 1, "one session");
    let whole = n.meter.stream_bytes.load(Ordering::SeqCst);
    assert!(whole < png.len() as u64 * 3 / 2, "read on, not again");
}

/// A sound's viewer is told of the link as the others are: the waveform the loss cut off is read
/// on once the host is back.
#[test]
fn nv_a_sound_viewer_follows_the_link() {
    let Some(tools) = crate::gui::media::fixtures::tools() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("s.wav");
    crate::gui::media::fixtures::long_sound(&tools, &path);
    let wav = std::fs::read(&path).unwrap();
    let mut n = net(view::Mode::Dual, &[("s.wav", &wav)]);
    n.open_until("s.wav", wav.len() as u64 / 2);
    n.until_shown("cannot read the waveform");
    n.cut();
    assert!(shows(&n.fx, "cannot read the waveform"));
    n.back();
    n.until("the waveform", |fx| {
        fx.b.ready() && !shows(fx, "cannot read the waveform")
    });
    assert_eq!(n.asked(), 1, "one session");
}

/// Esc leaves a viewer at once while the host is away; what comes back then is the list.
#[test]
fn nv_a_viewer_closed_while_down_stays_closed() {
    let mut n = net(view::Mode::Preview, &[]);
    n.fx.open("notes.txt");
    n.cut();
    n.fx.key(Key::Escape);
    assert!(n.fx.b.viewer.is_none());
    n.until_shown("notes.txt: no connection");
    n.back();
    n.until_shown("plain notes");
    assert!(n.fx.b.viewer.is_none());
    assert_eq!(n.asked(), 1, "the preview's session, none of the viewer's");
}

/// A Save under way as the host goes: it ends as it did before there was a link, its outcome said,
/// the edit kept; the host back, nothing is sent again by itself.
#[test]
fn nv_a_save_cut_off_is_not_repeated() {
    let mut n = net(view::Mode::Dual, &[]);
    let file = format!("{}/photo.png", n.fx.root);
    let before = std::fs::read(&file).unwrap();
    n.fx.open("photo.png");
    let gate = Gate::default();
    *n.gate.lock().unwrap() = Some((gate.clone(), "create_from"));
    edit_image(&mut n.fx);
    n.fx.drv.key(&mut n.fx.b, Key::S, command(false));
    gate.reached_running(&mut n.fx);
    n.cut();
    *n.gate.lock().unwrap() = None;
    n.back();
    n.fx.drv.idle(&mut n.fx.b, 3);
    gate.release();
    n.until("its end", |fx| {
        shows(fx, "not saved") && !shows(fx, "saving")
    });
    let asked = n.asked();
    n.fx.drv.idle(&mut n.fx.b, 20);
    assert_eq!(n.asked(), asked, "nothing sent again");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert!(n.fx.b.would_lose(), "the edit is kept");
}

/// While the host is away what a preview shows stays; a file the bar comes to then says why there
/// is none, Enter on it says the status row's line, and nothing connects. Once the host is back
/// the file under the bar is previewed, over one session.
#[test]
fn nv_the_preview_comes_back_for_the_file_under_the_bar() {
    let mut n = net(view::Mode::Preview, &[]);
    n.fx.select("notes.txt");
    n.until_shown("plain notes");
    n.cut();
    n.fx.drv.idle(&mut n.fx.b, 5);
    assert!(shows(&n.fx, "plain notes"), "it stays");
    for name in ["zeta.md", "main.rs"] {
        n.fx.select(name);
        n.until_shown(&format!("{name}: no connection"));
        n.fx.settle();
    }
    n.fx.key(Key::Enter);
    assert!(n.fx.b.viewer.is_none() && n.fx.b.opening.is_none());
    assert_eq!(n.status(), NO_CONNECTION);
    assert!(shows(&n.fx, "main.rs: no connection"));
    n.back();
    n.until_shown("// a comment");
    assert_eq!(n.asked(), 1, "one session");
}

/// A preview that failed for want of the host — the card says so — is prepared again once it is
/// back, no key pressed; a stream shown is asked, and one whose file changed is made again.
#[test]
fn nv_a_failed_preview_is_prepared_again() {
    let mut n = net(view::Mode::Preview, &[]);
    n.fx.select("notes.txt");
    n.until_shown("plain notes");
    n.lose();
    n.fx.select("main.rs");
    n.until("the card", |fx| fx.b.preview.shown_card());
    assert!(shows(&n.fx, "no connection: "));
    n.cut();
    assert!(n.fx.b.preview.shown_card(), "it stays");
    n.back();
    n.until_shown("// a comment");
    assert_eq!(n.asked(), 1, "one session");
    n.cut();
    std::fs::write(format!("{}/main.rs", n.fx.root), "// another one\n").unwrap();
    n.back();
    n.until_shown("// another one");
}

/// A preparation under way over the session that went: the next one does not wait for it once the
/// host is back, and what the old one brings at last is shown to nobody.
#[test]
fn nv_a_preparation_on_the_lost_session_is_left() {
    // A name that says no kind: it is sniffed.
    let mut n = net(view::Mode::Preview, &[("words", b"words of no kind\n")]);
    n.fx.select("notes.txt");
    n.until_shown("plain notes");
    let gate = Gate::default();
    *n.gate.lock().unwrap() = Some((gate.clone(), "read_head"));
    // Its session goes, so the next preparation makes a new one, which stops at the sniff.
    n.meter.lose();
    n.fx.select("words");
    gate.reached_running(&mut n.fx);
    let spawned = n.fx.b.preview.spawned();
    n.cut();
    *n.gate.lock().unwrap() = None;
    n.back();
    n.until_shown("words of no kind");
    assert_eq!(n.fx.b.preview.spawned(), spawned + 1);
    gate.release();
    n.fx.drv.idle(&mut n.fx.b, 10);
    assert!(shows(&n.fx, "words of no kind"));
}

/// The git panel on `box`, its `git` run as a remote's: the rows stay while the host is away, with
/// the bar on its commit, and nothing of git is started, by the focus neither. Once it is back
/// they are read as for a window that gains the focus, and the red line of the read that failed
/// goes; so does the one that said why a folder has no panel.
#[test]
fn nv_the_git_panel_comes_back_and_its_red_line_goes() {
    let Some(git) = fixture::git() else { return };
    let repo = small(&git);
    let sh = (fixture::env(&repo.home()).into_iter())
        .fold(ShellGit::new("/bin/sh", "box"), |g, (k, v)| {
            g.with_env(k, v)
        })
        .with_env("PATH", std::env::var_os("PATH").unwrap_or_default());
    let faults = sh.faults();
    let runner = GitRunner::shell(sh);
    let mut g = Gx::over(
        repo,
        None,
        Some("box"),
        Arc::new(move || Ok(runner.clone())),
    );
    g.ready_in_git();
    let script = Script::new();
    let (link, mut worker) = Link::stepped(script.clone());
    g.fx.b.set_link(link);
    g.idle(1);
    g.bar_to("first");
    let rows = g.subjects();
    let bar = |g: &Gx| git_panel::RowKey::of(g.fx.b.git.panels[0].view.bar_row().unwrap());
    let on = bar(&g);
    let ctx = g.fx.drv.ctx.clone();
    let refresh = |g: &mut Gx| {
        g.fx.b.start_read(&ctx, 0, true, 0);
        g.idle(1);
    };
    // Both tries of each read of a refresh are lost.
    faults.lose.store(u32::MAX, Ordering::SeqCst);
    refresh(&mut g);
    g.until("the reads fail", |b| {
        b.git.panels[0].view.status_line().error
    });
    script.cut();
    script.told().master = None;
    worker.turn();
    g.idle(1);
    let dispatched = faults.dispatched.load(Ordering::SeqCst);
    refresh(&mut g);
    g.cmd(Key::R);
    g.idle(3);
    assert_eq!(faults.dispatched.load(Ordering::SeqCst), dispatched);
    assert_eq!((g.subjects(), g.status()), (rows, NO_CONNECTION.into()));
    // The folder's own answer was lost too (03 §2.3's line, which outlived the loss).
    let lost = "git panel: ssh cannot ask here";
    g.fx.b.git.said_last = Some((g.fx.root.clone(), lost.into()));
    g.fx.b.status = Status::error(lost);
    g.repo.write("c.txt", "three\n");
    g.repo.commit("while it was away");
    faults.lose.store(0, Ordering::SeqCst);
    script.told().host = Host::Answers;
    run(&script, &mut worker, 60);
    g.until("the new commit", |b| {
        let view = &b.git.panels[0].view;
        (0..view.rows().len()).any(|i| {
            view.line(i)
                .is_some_and(|r| r.subject == "while it was away")
        })
    });
    assert!(!g.status().contains("git panel"), "{}", g.status());
    assert_eq!(bar(&g), on, "the bar on its commit");
}
