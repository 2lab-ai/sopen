//! WV-A's tests (09 §10–§11, "Engines"): the WKWebView engine in a real window. Each scenario runs
//! in a child process — this test binary again — on that process's main thread, where AppKit and
//! WebKit must run: libtest runs every test on a thread of its own, so a Mach-O initializer
//! ([`CHILD_MAIN`]) takes the child over before libtest's `main` and exits with the scenario's
//! result. The window is borderless and off every screen, and the child never becomes the active
//! app, so it takes no focus from anyone.
//!
//! The window tests run only with `SOPEN_REQUIRE_WEBKIT=1` (09 §11; macOS CI sets it) and skip with
//! a note without it: WebKit is always on a Mac, a window opening under the developer's hands is
//! what the variable asks for. A scenario that panics, crashes or outlives its watchdog fails its
//! test, and a child still running at the parent's deadline is killed. The tests below the window
//! tests need no window and always run.

use super::*;
use crate::gui::web::address::{close_tunnel, HELD_WAIT};
use crate::gui::web::{
    after_pass, compose, set_parent, snapshots, Content, Settings, Snapshot, Web,
};
use crate::origin::tunnel::{Spec, Tunnel};
use crate::scheme::{Head, Reply, Request, Server};
use objc2::rc::Weak as ObjcWeak;
use objc2::ClassType;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSWindowStyleMask,
};
use std::io::{Read as _, Write as _};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

mod back;

/// Set in the child: the scenario it runs.
const CHILD: &str = "SOPEN_WEBKIT_CHILD";
/// The child's last line when its scenario passed.
const PASSED: &str = "sopen-webkit-scenario-passed";
/// The child's line for each process it stops ([`Stopped`]), its pid after it: the parent
/// continues one the child left stopped, however the child ended.
const STOPPED: &str = "sopen-webkit-stopped ";
/// A child still running after this long ends itself, failing its test ([`CHILD_WATCHDOG`] sets
/// another, in milliseconds).
const WATCHDOG: Duration = Duration::from_secs(90);
const CHILD_WATCHDOG: &str = "SOPEN_WEBKIT_CHILD_WATCHDOG_MS";
/// The parent kills a child still running this long after it started, whatever the child does.
const DEADLINE: Duration = Duration::from_secs(120);
/// How long a scenario waits for what must happen — a page's load, its title, a request reaching
/// the server, a context menu, a snapshot, a view's release and its web process's end, which go
/// through WebKit's own processes — in seconds: only a hang reaches it. A loaded machine can hold
/// the web process for seconds, so a shorter bound decides a race, not a failure. Under
/// [`WATCHDOG`], so a hang in a wait begun within their difference of the scenario's start fails
/// there, by name, before the watchdog.
const PATIENCE: f64 = 60.0;
const _: () = assert!((PATIENCE as u64) < WATCHDOG.as_secs());

#[used]
#[link_section = "__DATA,__mod_init_func"]
static CHILD_MAIN: extern "C" fn() = child_main;

/// Before libtest's `main`, on the main thread: in a child, its scenario, then the process ends.
extern "C" fn child_main() {
    let Ok(name) = std::env::var(CHILD) else {
        return;
    };
    let watchdog = std::env::var(CHILD_WATCHDOG)
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(WATCHDOG, Duration::from_millis);
    std::thread::spawn(move || {
        std::thread::sleep(watchdog);
        eprintln!("the scenario did not end within {watchdog:?}");
        let _ = std::io::stderr().flush();
        let _ = std::io::stdout().flush();
        // At once, from this thread: no exit handler runs beside the stuck main thread.
        // SAFETY: ends the process.
        unsafe { libc::_exit(124) };
    });
    let passed = std::panic::catch_unwind(|| scenario(&name)).is_ok();
    if passed {
        println!("{PASSED}");
    }
    let _ = std::io::stdout().flush();
    std::process::exit(if passed { 0 } else { 101 });
}

/// The scenario `name` in a child, its output (`None`: skipped without `SOPEN_REQUIRE_WEBKIT=1`).
fn webkit(name: &str) -> Option<String> {
    let temp = tempfile::tempdir().unwrap();
    webkit_in(name, temp.path())
}

/// [`webkit`] with `temp` as the child's temp folder (`TMPDIR`): the rule-list folders it makes
/// and sweeps are there, and the test sees what the child left in it.
fn webkit_in(name: &str, temp: &std::path::Path) -> Option<String> {
    if std::env::var("SOPEN_REQUIRE_WEBKIT").as_deref() != Ok("1") {
        eprintln!("skipped: {name} opens a WebKit window; SOPEN_REQUIRE_WEBKIT=1 runs it");
        return None;
    }
    let ran = child(name, temp, &[], DEADLINE);
    let text = format!("{}{}", ran.stdout, ran.stderr);
    println!("{text}");
    assert!(!ran.killed, "{name} outlived {DEADLINE:?}: killed\n{text}");
    assert!(ran.status.success(), "{name}: {:?}\n{text}", ran.status);
    assert!(
        ran.stdout.lines().last() == Some(PASSED),
        "{name} did not run in the child:\n{text}"
    );
    Some(ran.stdout)
}

/// What a child did.
struct Ran {
    status: std::process::ExitStatus,
    stdout: String,
    stderr: String,
    /// The parent killed it at the deadline.
    killed: bool,
    took: Duration,
}

/// This test binary again, as the child running `name` with `env` added, killed if it is still
/// running at `deadline`.
fn child(name: &str, temp: &std::path::Path, env: &[(&str, &str)], deadline: Duration) -> Ran {
    use std::process::Stdio;
    let start = Instant::now();
    let mut process = std::process::Command::new(std::env::current_exe().unwrap())
        // Should the initializer not run, libtest finds no test by this name and runs nothing.
        .args(["--exact", "sopen-webkit-child"])
        .env(CHILD, name)
        .env("TMPDIR", temp)
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = vec![];
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let stdout = read(process.stdout.take().map(|p| Box::new(p) as _));
    let stderr = read(process.stderr.take().map(|p| Box::new(p) as _));
    let mut killed = false;
    let status = loop {
        if let Some(status) = process.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() >= deadline {
            let _ = process.kill();
            killed = true;
            break process.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stdout = stdout.join().unwrap();
    for pid in stdout.lines().filter_map(|l| l.strip_prefix(STOPPED)) {
        if let Some(pid) = pid.parse().ok().filter(|pid| alive(*pid)) {
            // SAFETY: SIGCONT, which does nothing to a process that is not stopped.
            unsafe { libc::kill(pid, libc::SIGCONT) };
        }
    }
    Ran {
        status,
        stdout,
        stderr: stderr.join().unwrap(),
        killed,
        took: start.elapsed(),
    }
}

// ---------------------------------------------------------------------------------------------
// The window tests.

/// A file page served through the scheme from the test's server renders in the view, at its
/// frame: its document and title read back, its stylesheet asked through the scheme, and its
/// snapshot — four colours at their corners, at the window's scale — composed where the frame is.
#[test]
fn wv_a_a_page_served_through_the_scheme_renders() {
    webkit("render");
}

/// X-W1's rule: no call on a task after WebKit stopped it — a stop before its head, mid-body,
/// and after its last byte before its end; what the server sends after the stop is dropped.
#[test]
fn wv_a_no_task_call_after_a_stop() {
    webkit("stops");
}

/// §3.3: a file view loads nothing outside the scheme — an image, a stylesheet, a frame of an
/// outside server never reach it, and the row counts them; a meta refresh or a load out is
/// refused and said; preconnect, dns-prefetch and prefetch hints open no connection — the same
/// pages without the rule list do reach it (the control). Nothing loads before the list is on
/// the view; the list's folder is the process's own, a killed sopen's is swept, and it is gone
/// after the exit.
#[test]
fn wv_a_a_request_outside_the_scheme_is_blocked() {
    let temp = tempfile::tempdir().unwrap();
    let Some(out) = webkit_in("rules", temp.path()) else {
        return;
    };
    let folder = out
        .lines()
        .find_map(|l| l.strip_prefix("rules-folder "))
        .expect("the child names its rule-list folder");
    let folder = std::path::Path::new(folder);
    assert!(folder.starts_with(temp.path()), "{}", folder.display());
    assert!(
        !folder.exists(),
        "{} is left after the exit",
        folder.display()
    );
    let left: Vec<_> = std::fs::read_dir(temp.path()).unwrap().flatten().collect();
    assert!(left.is_empty(), "the child left {left:?}");
}

/// §3.3: scripts are off in a file view — its `<script>` does not run; on (F2's engine half),
/// the same page's does (the control); off again, not.
#[test]
fn wv_a_scripts_off_means_a_script_does_not_run() {
    webkit("scripts");
}

/// §2.5: no cookie is shared between two views — the view that was given a cookie sends it
/// back (the control), another view of the same origin does not.
#[test]
fn wv_a_two_views_do_not_share_cookies() {
    webkit("cookies");
}

/// §2.2 through [`Web`] on the process's own engine: the view goes into winit's view at its rect
/// on the first frame that draws it, hides on a frame that does not or under something egui
/// paints above it (taking the keyboard back first), and while held unshown; the screenshot hook
/// gets its picture; closed, dropped or torn down with its window, it leaves the window, is
/// released, its web process ends, and the key monitor goes with the last view.
#[test]
fn wv_a_the_view_follows_web() {
    webkit("follow");
}

/// 19 §3 on the engine: a page some of whose pictures the loss cut off is loaded again as the
/// host comes back, at its scroll place and over one new session; one that had all it asked for,
/// scrolled and its form half filled in, is left as it is; one whose first load was cut off
/// comes.
#[test]
fn nt_a_page_comes_back_at_its_place() {
    webkit("back");
}

/// F-timing: a web process held up at its view's close — stopped (SIGSTOP) for 3 s, as a loaded
/// machine can hold it — still ends once it runs again, and the teardown's waits pass: a stall
/// decides nothing. The stop held it: it was still there when it was continued.
#[test]
fn wv_a_a_web_process_held_up_at_the_close_still_ends() {
    webkit("stalled");
}

/// §2.4 and the preview (§2.2): the key monitor hands Esc, the F-keys and Cmd+W/Q/digits back to
/// sopen while the page has the keyboard — Esc consumed with its repeats and release, the
/// others passed on — and nothing else; installed, AppKit runs it, removed, it does not (the
/// control). A preview's shield is hit instead of the page and its view never keeps the keyboard;
/// handed over, the page is hit.
#[test]
fn wv_a_the_monitor_and_the_shield() {
    webkit("keys");
}

/// §3.2's no downloads, no windows: the context menu WebKit opens on a link or an image offers
/// no Download … and no Open … in New Window — in a file view and in an address window — and
/// invoking a download item, were one offered, reaches no server; Copy Link and Copy Image stay
/// (the menu was WebKit's real one).
#[test]
fn wv_a_the_context_menu_offers_no_download_and_no_new_window() {
    webkit("menu");
}

/// §3.3 through the close: a file view whose page keeps asking for outside images (a CSS
/// animation through 200 addresses) reaches nothing while it closes; and a closed view that
/// something still holds stays contained — its policy refuses, its rule list stays — so a load
/// into it reaches nothing.
#[test]
fn wv_a_a_closing_view_stays_contained() {
    webkit("closing");
}

/// §2.2's ATS measurement: plain `http://` to an IP, to `localhost` and to dotted names, each
/// load's outcome and time printed. The IP and `localhost` load. App Transport Security refuses
/// before any lookup (`-1022`); `sopen-ats.invalid` — a dotted name nothing resolves, so no
/// network — must fail at the lookup instead (`-1003`): ATS let plain http to a name through.
/// `sopen.localhost` (a dotted name the system resolves to loopback) is printed, not required.
#[test]
fn wv_a_ats_and_plain_http() {
    webkit("ats");
}

/// 16 §6.1, owner message 40 item 9 (must-fix 1): a page from a session, held to the tunnel's
/// origin (`Opened::Held`), reaches nothing else — a second loopback server here, as A's own
/// would be, sees no TCP connection and no UDP datagram: not for an image, a stylesheet, an
/// iframe, a `fetch`, a WebSocket, the hints that connect without a request, a form posted to it,
/// a redirect of the main frame or of an image to it, a script's `location`, a link on the page,
/// a script's click on a link to it (refused and said; no preconnect: `held_store`), WebTransport
/// from the page, a Worker or a subframe (off: `typeof WebTransport` and `typeof
/// RTCPeerConnection` are `undefined`), XHR, EventSource, `sendBeacon`, `<a ping>`, a CSP
/// report, `@font-face`, `<object>`, `<embed>`, `<audio>`, a video redirected out, a Worker's
/// `fetch` and `importScripts`, a SharedWorker's and a service worker's `fetch`; its context
/// menu has no Share and no Search With. The page's own subresource, `fetch` and WebSocket reach
/// the origin. The control: the same pages in an address window (09 §7, no list, no switches)
/// get through to its second server, WebTransport there, Share in its menu.
#[test]
fn m40_url_a_held_page_reaches_nothing_but_its_origin() {
    webkit("held");
}

/// [`m40_url_a_held_page_reaches_nothing_but_its_origin`]'s WebTransport and WebRTC part.
#[test]
fn m40_url_a_held_page_has_no_webtransport_or_webrtc() {
    webkit("held-features");
}

/// [`m40_url_a_held_page_reaches_nothing_but_its_origin`]'s probed vectors.
#[test]
fn m40_url_a_held_pages_probed_vectors_reach_nothing() {
    webkit("held-vectors");
}

/// [`m40_url_a_held_page_reaches_nothing_but_its_origin`]'s context menu: no Share, no Search
/// With.
#[test]
fn m40_url_a_held_pages_menu_hands_nothing_off() {
    webkit("held-menu");
}

/// 16 §6.1, M40-url round 3, in production order: a held page behind a real tunnel (its relays a
/// stand-in ssh, `nc`, to the page's server) polls — itself, a Worker, a SharedWorker, a
/// WebSocket, its service worker's fetches and updates. The session's pipe ends: the tunnel ends
/// its relays and keeps its port bound, refusing; with no frame drawn and no seal yet, nothing
/// more reaches the page's server, and no listener of the test's can take the port. Then the
/// seal (the window's `logic`), a reload and a load: still nothing. The window's close (the
/// tunnel dropped) frees the port. The page stays (its document unchanged).
#[test]
fn m40_url_a_sealed_view_loads_nothing() {
    webkit("sealed");
}

/// 16 §6.1, M40-url round 4: the window's close leaves no moment where the closed page reaches
/// the freed port: the view sealed as it closes, the tunnel refusing while its relays end and
/// WebKit's processes go, the listener last — a listener of the test's that takes the port right
/// after sees nothing.
#[test]
fn m40_url_the_windows_close_leaves_the_port_to_nothing() {
    webkit("closing-held");
}

/// F-mac-close-race: the same with WebKit's network process stopped (SIGSTOP) at the close, as a
/// loaded machine can hold it, and continued once the port is another's: it is gone before the
/// port is free, so what the page had asked of it is never carried out. A seal alone is a message
/// it reads too late (RED: the page's requests reached the port).
#[test]
fn m40_url_a_network_process_held_up_at_the_close_reaches_nothing() {
    webkit("closing-held-network");
}

/// [`m40_url_a_network_process_held_up_at_the_close_reaches_nothing`], with the page's web
/// process the one stopped.
#[test]
fn m40_url_a_web_process_held_up_at_the_close_reaches_nothing() {
    webkit("closing-held-web");
}

/// [`m40_url_a_network_process_held_up_at_the_close_reaches_nothing`] on a WebKit that does not
/// list its processes ([`listed`]): the view's own word for them does.
#[test]
fn m40_url_a_webkit_without_the_process_list_ends_them_too() {
    webkit("closing-held-unlisted");
}

/// [`m40_url_a_network_process_held_up_at_the_close_reaches_nothing`] on a WebKit whose list lacks
/// them: a list is no proof that nothing else is there, the view's own word is asked too.
#[test]
fn m40_url_processes_missing_from_webkits_list_are_ended_too() {
    webkit("closing-held-empty-list");
}

/// F-mac-close-race: a held view's close ends nothing of another view's. With one open in the same
/// process — no run of sopen's has one — the page's own web process goes, the other view's web
/// process and the network process both use stay, and as that one may still have a request of the
/// page's, the port is not let go: it refuses for as long as that process is there, past the
/// wait's bound. The window is ordered out before the wait.
#[test]
fn m40_url_a_held_views_close_ends_no_other_views_process() {
    webkit("closing-held-beside");
}

// ---------------------------------------------------------------------------------------------
// The scenarios (the child, on its main thread).

fn scenario(name: &str) {
    if name == "hang" {
        // The watchdogs' own test: a scenario that never ends, after a line that is not UTF-8.
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\xff before the hang\n");
        let _ = out.flush();
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
    let mtm = MainThreadMarker::new().expect("the initializer runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    // No Dock icon, never active: the child takes no focus.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    autoreleasepool(|_| match name {
        "render" => render(mtm),
        "stops" => stops(mtm),
        "rules" => rules(mtm),
        "scripts" => scripts(mtm),
        "cookies" => cookies(mtm),
        "follow" => follow(mtm),
        "back" => back::back(mtm),
        "stalled" => stalled(mtm),
        "keys" => keys(mtm),
        "menu" => menu(mtm),
        "closing" => closing(mtm),
        "ats" => ats(mtm),
        "held" => held(mtm, HeldPart::Base),
        "held-features" => held(mtm, HeldPart::Features),
        "held-vectors" => held(mtm, HeldPart::Vectors),
        "held-menu" => held(mtm, HeldPart::Menu),
        "sealed" => sealed(mtm),
        "closing-held" => closing_held(mtm, None),
        "closing-held-network" => closing_held(mtm, Some(Stop::Network)),
        "closing-held-web" => closing_held(mtm, Some(Stop::Web)),
        "closing-held-unlisted" => {
            LIST.with(|l| l.set(List::None));
            closing_held(mtm, Some(Stop::Network));
        }
        "closing-held-empty-list" => {
            LIST.with(|l| l.set(List::Empty));
            closing_held(mtm, Some(Stop::Network));
        }
        "closing-held-beside" => closing_beside(mtm),
        other => panic!("no scenario {other}"),
    });
}

fn render(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let site = Site::with(&[
        ("/index.html", "text/html", QUADRANTS.as_bytes()),
        (
            "/style.css",
            "text/css",
            b"body { margin: 0; background: #fff }",
        ),
    ]);
    let start = Instant::now();
    let mut view = rig.page(&engine, &site, false);
    let rect = egui::Rect::from_min_size(egui::pos2(20.0, 10.0), egui::vec2(200.0, 120.0));
    view.show(&rig, rect);
    view.page.load(&view.host.url("index.html"));
    view.until("the page finished", |e| e.contains(&Event::Finished));
    let finished = start.elapsed();
    assert!(
        view.seen.contains(&Event::Document("index.html".into())),
        "{:?}",
        view.seen
    );
    wait("its title", PATIENCE, || view.title() == "sopen page");
    assert!(site.started("/style.css").is_some(), "{:?}", site.said());
    // A link preview would load the link in a WebKit view of its own (§3.4).
    assert!(
        !unsafe { view.web().allowsLinkPreview() },
        "no link preview"
    );
    let frame = view.web().frame();
    assert_eq!(
        (
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height
        ),
        (20.0, 10.0, 200.0, 120.0),
        "the frame is the rect, in points"
    );
    let scale = rig.scale();
    let start = Instant::now();
    let picture = view.snapshot().expect("a picture");
    let took = start.elapsed();
    let [w, h] = picture.size;
    assert_eq!(
        [w, h],
        [(200.0 * scale) as usize, (120.0 * scale) as usize],
        "the window's scale"
    );
    for (x, y, colour) in [
        (w / 4, h / 4, "red"),
        (3 * w / 4, h / 4, "green"),
        (w / 4, 3 * h / 4, "blue"),
        (3 * w / 4, 3 * h / 4, "yellow"),
    ] {
        assert_eq!(colour_of(picture[(x, y)]), colour, "at {x},{y}");
    }
    // The screenshot hook's compose: the read-back is empty where the page is.
    let size = [(400.0 * scale) as usize, (300.0 * scale) as usize];
    let mut window = egui::ColorImage::filled(size, egui::Color32::WHITE);
    compose(
        &mut window,
        scale as f32,
        &[Snapshot {
            rect,
            image: picture,
        }],
    );
    let at = |x: f32, y: f32| window[((x * scale as f32) as usize, (y * scale as f32) as usize)];
    assert_eq!(colour_of(at(30.0, 20.0)), "red");
    assert_eq!(colour_of(at(210.0, 120.0)), "yellow");
    assert_eq!(at(10.0, 5.0), egui::Color32::WHITE, "outside the frame");
    println!(
        "rendered: finished {} ms after the view was made; snapshot {w}x{h} in {:.1} ms",
        finished.as_millis(),
        took.as_secs_f64() * 1e3
    );
    view.page.close();

    // Closed and still held, a view keeps none of its WebKit objects: its content controller
    // (and the rule list on it) and its scheme handler go with the close, not the drop.
    let (closed, controller, handler) = autoreleasepool(|_| {
        let mut view = rig.page(&engine, &site, false);
        view.show(&rig, rect);
        view.page.load(&view.host.url("index.html"));
        view.until("the page finished", |e| e.contains(&Event::Finished));
        let (controller, handler) = view.page.inner().objects();
        view.page.close();
        (view, controller, handler.expect("a file view's handler"))
    });
    wait("the controller and the handler released", PATIENCE, || {
        controller.load().is_none() && handler.load().is_none()
    });
    drop(closed);
}

fn stops(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let site = Site::with(&[
        ("/next.html", "text/html", b"<title>next</title>"),
        ("/n1.html", "text/html", b"<title>n1</title>"),
        ("/n2.html", "text/html", b"<title>n2</title>"),
        ("/n3.html", "text/html", b"<title>n3</title>"),
    ]);
    for held in ["/a.html", "/b.html", "/c.html"] {
        site.hold(held);
    }
    let mut view = rig.page(&engine, &site, false);
    view.show(&rig, rig.full());
    let html = big_page(256 * 1024);
    let mut next = 0;
    // A later live request: once its head is called, the drain has gone past every message
    // sent before it — the stopped request's late ones among them.
    let mut later = |view: &mut Shown| {
        next += 1;
        let path = format!("/n{next}.html");
        view.page.load(&view.host.url(&path));
        let ok = spin(PATIENCE, || site.starts(&path) > 0);
        assert!(
            ok,
            "a later request: {:?}\n{:?}\n{:?}",
            site.said(),
            view.log(),
            {
                view.drain_events();
                &view.seen
            }
        );
        let id = site.last_start(&path);
        wait("the later request's head", PATIENCE, || {
            view.log().contains(&Glue::Call(id, "head"))
        });
    };

    // Before its head.
    view.page.load(&view.host.url("a.html"));
    let (a, reply) = site.take_held("/a.html");
    let raw = reply.raw();
    let task = view.page.inner().task(a).expect("the glue holds a's task");
    view.page.load(&view.host.url("next.html"));
    wait("WebKit stops a before its head", PATIENCE, || {
        view.log().contains(&Glue::Stop(a))
    });
    assert!(site.stopped(a), "the server was told");
    // Were a call ever made on a stopped task, WebKit's exception is caught: the task is dropped
    // and nothing ends the process.
    assert!(
        !view.page.inner().call(a, &task, Call::Data(b"x".to_vec())),
        "WebKit threw on the stopped task, and the glue caught it"
    );
    assert!(view.page.inner().task(a).is_none());
    drop(task);
    raw.head(Head::whole("text/html", 4));
    raw.data(b"late".to_vec());
    raw.done();
    drop(reply);
    later(&mut view);
    assert_no_call_after_stop(&view.log(), a);

    // Mid-body.
    view.page.load(&view.host.url("b.html"));
    let (b, reply) = site.take_held("/b.html");
    let raw = reply.raw();
    let mut body = reply.head(Head::whole("text/html", html.len() as u64));
    body.data(html[..64 * 1024].to_vec()).unwrap();
    wait("b's first piece reaches WebKit", PATIENCE, || {
        view.log().contains(&Glue::Call(b, "data"))
    });
    view.page.load(&view.host.url("next.html"));
    wait("WebKit stops b mid-body", PATIENCE, || {
        view.log().contains(&Glue::Stop(b))
    });
    assert!(site.stopped(b), "the server was told");
    raw.data(html[64 * 1024..].to_vec());
    raw.done();
    drop(body);
    later(&mut view);
    assert_no_call_after_stop(&view.log(), b);

    // After its last byte, before its end.
    view.page.load(&view.host.url("c.html"));
    let (c, reply) = site.take_held("/c.html");
    let raw = reply.raw();
    let mut body = reply.head(Head::whole("text/html", html.len() as u64));
    body.data(html[..WINDOW_PIECE].to_vec()).unwrap();
    body.data(html[WINDOW_PIECE..].to_vec()).unwrap();
    assert_eq!(body.left(), 0, "every byte sent");
    wait("c's last piece reaches WebKit", PATIENCE, || {
        view.log()
            .iter()
            .filter(|g| **g == Glue::Call(c, "data"))
            .count()
            == 2
    });
    view.page.load(&view.host.url("next.html"));
    wait("WebKit stops c after its last byte", PATIENCE, || {
        view.log().contains(&Glue::Stop(c))
    });
    assert!(site.stopped(c), "the server was told");
    raw.done();
    drop(body);
    later(&mut view);
    assert_no_call_after_stop(&view.log(), c);
    assert!(!view.log().contains(&Glue::Call(c, "done")));
    println!("stops: before the head, mid-body (64 KiB of 256 KiB), after the last byte: no call after any");
    view.page.close();
}

fn rules(mtm: MainThreadMarker) {
    // A sopen that died left its folder; this one's is made at the start.
    let temp = std::env::temp_dir();
    let stale = temp.join(format!("{RULES_PREFIX}{}-0123", dead_pid()));
    std::fs::create_dir_all(&stale).unwrap();
    let rig = Rig::new(mtm);
    let start = Instant::now();
    let engine = WebKit::start(mtm);
    assert!(!stale.exists(), "a dead process's folder is swept");
    let outside = Http::start();
    let page = format!(
        "<title>out</title><img src='http://127.0.0.1:{p}/i.png'>\
         <link rel=stylesheet href='http://127.0.0.1:{p}/s.css'>\
         <iframe src='http://127.0.0.1:{p}/f.html'></iframe>",
        p = outside.port
    );
    let refresh = format!(
        "<title>refresh</title><meta http-equiv=refresh content='0;url=http://127.0.0.1:{}/meta'>",
        outside.port
    );
    // Hints that open a connection, or look a name up, without a request.
    let hints = Http::start();
    let pre = format!(
        "<title>pre</title><link rel=preconnect href='http://127.0.0.1:{p}/'>\
         <link rel=dns-prefetch href='//127.0.0.1:{p}/'>\
         <link rel=prefetch href='http://127.0.0.1:{p}/pf'>",
        p = hints.port
    );
    let site = Site::with(&[
        ("/out.html", "text/html", page.as_bytes()),
        ("/refresh.html", "text/html", refresh.as_bytes()),
        ("/pre.html", "text/html", pre.as_bytes()),
    ]);
    // The first view, made while the list compiles: its load waits for it.
    let mut view = rig.page(&engine, &site, false);
    view.show(&rig, rig.full());
    view.page.load(&view.host.url("out.html"));
    assert!(view.log().is_empty(), "nothing asked before the list");
    view.until("the page finished", |e| e.contains(&Event::Finished));
    let finished = start.elapsed();
    let compiled = view.log().iter().position(|g| *g == Glue::Ruled);
    let first = view.log().iter().position(|g| matches!(g, Glue::Start(_)));
    assert!(
        compiled.is_some() && compiled < first,
        "the list is on the view before its first request: {:?}",
        view.log()
    );
    // The row's count of the page's three, then a second for anything more to show — a fourth
    // blocked or a connection out.
    view.until("three blocked", |e| {
        e.iter().any(|e| matches!(e, Event::Blocked(n) if *n >= 3))
    });
    spin(1.0, || false);
    view.drain_events();
    assert_eq!(outside.accepted(), 0, "{:?}", outside.log());
    let blocked = view.seen.iter().rev().find_map(|e| match e {
        Event::Blocked(n) => Some(*n),
        _ => None,
    });
    assert_eq!(blocked, Some(3), "the row's count: {:?}", view.seen);
    let ours = RULES_DIR.get().expect("the list's folder").clone();
    let files = std::fs::read_dir(&ours).unwrap().count();
    assert!(files > 0, "the compiled list is in {}", ours.display());
    println!(
        "rules: compiled and the page finished {} ms after the engine started; {blocked:?} outside requests blocked",
        finished.as_millis()
    );
    println!("rules-folder {}", ours.display());
    // Navigations of the main frame out of the scheme — the page's own (a meta refresh) and a
    // load asked of the view — are refused and said, and nothing reaches the outside server: not
    // even the bare connect WebKit makes for a load it is asked before its policy decides.
    let meta = format!("http://127.0.0.1:{}/meta", outside.port);
    view.page.load(&view.host.url("refresh.html"));
    view.until("the page's navigation out refused", |e| {
        e.contains(&Event::Refused {
            target: meta.clone(),
            clicked: false,
        })
    });
    spin(0.5, || false);
    assert_eq!(outside.accepted(), 0, "the refresh: {:?}", outside.log());
    let away = format!("http://127.0.0.1:{}/away", outside.port);
    view.page.load(&away);
    view.until("the load out refused", |e| {
        e.contains(&Event::Refused {
            target: away.clone(),
            clicked: false,
        })
    });
    spin(0.5, || false);
    assert_eq!(outside.accepted(), 0, "{:?}", outside.log());
    view.page.load(&view.host.url("pre.html"));
    view.until("the hints page", |e| {
        e.iter().filter(|e| **e == Event::Finished).count() >= 2
    });
    spin(1.0, || false);
    let ruled_hints = hints.accepted();
    view.page.close();

    // The control: the same page without the list reaches the outside server.
    let (events, rx) = Events::new();
    let host = Host::new();
    let control = engine
        .open_unruled(Opening {
            content: Opened::Page {
                host: host.clone(),
                server: site.server(),
            },
            preview: false,
            scripts: false,
            events,
        })
        .unwrap();
    let mut control = Shown::new(control, host, rx);
    control.show(&rig, rig.full());
    control.page.load(&control.host.url("out.html"));
    wait("the control reaches the outside server", PATIENCE, || {
        outside.accepted() >= 2
    });
    assert_eq!(
        ruled_hints,
        0,
        "a hint opened a connection: {:?}",
        hints.log()
    );
    control.page.load(&control.host.url("pre.html"));
    wait("the control's hints connect", PATIENCE, || {
        hints.accepted() > 0
    });
    println!(
        "rules: hints (preconnect, dns-prefetch, prefetch): {ruled_hints} connections accepted \
         with the list, {} without (the control)",
        hints.accepted()
    );
    control.page.close();
}

fn scripts(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let site = Site::with(&[("/js.html", "text/html", JS_PAGE.as_bytes())]);
    // Once its `loads`th load finished and the title came — the page's own (`before`) or its
    // script's (`ran`) — half a second more for a script that would retitle it to do so.
    let titled = |view: &mut Shown, loads: usize, title: &str, what: &str| {
        view.until("the page finished", |e| {
            e.iter().filter(|e| **e == Event::Finished).count() >= loads
        });
        spin(PATIENCE, || view.title() == title);
        spin(0.5, || false);
        assert_eq!(view.title(), title, "{what}");
    };
    let mut view = rig.page(&engine, &site, false);
    view.show(&rig, rig.full());
    view.page.load(&view.host.url("js.html"));
    titled(&mut view, 1, "before", "scripts off");
    // The engine holds a file view's scripts off, whatever its caller asks (§3.3, R1).
    view.page.set_scripts(true);
    view.page.reload();
    titled(&mut view, 2, "before", "asked on later");
    view.page.close();
    let (events, rx) = Events::new();
    let host = Host::new();
    let page = engine
        .open_page(Opening {
            content: Opened::Page {
                host: host.clone(),
                server: site.server(),
            },
            preview: false,
            scripts: true,
            events,
        })
        .unwrap();
    let mut view = Shown::new(page, host, rx);
    view.show(&rig, rig.full());
    view.page.load(&view.host.url("js.html"));
    titled(&mut view, 1, "before", "opened with scripts asked on");
    view.page.close();
    // The control: an address window's scripts run.
    let server = Http::start();
    let origin = format!("http://127.0.0.1:{}", server.port);
    let mut view = rig.address(&engine, &origin);
    view.show(&rig, rig.full());
    view.page.load(&format!("{origin}/js"));
    titled(&mut view, 1, "ran", "scripts on (the control)");
    view.page.set_scripts(false);
    view.page.reload();
    titled(&mut view, 2, "before", "off");
    view.page.close();
}

fn cookies(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let server = Http::start();
    let origin = format!("http://127.0.0.1:{}", server.port);
    let mut one = rig.address(&engine, &origin);
    let mut two = rig.address(&engine, &origin);
    one.show(&rig, rig.full());
    two.show(&rig, rig.full());
    assert!(!unsafe { one.web().allowsLinkPreview() }, "no link preview");
    let visit = |view: &mut Shown, path: &str, title: &str| {
        let loads = view.count(&Event::Finished);
        view.page.load(&format!("{origin}{path}"));
        view.until(path, |e| {
            e.iter().filter(|e| **e == Event::Finished).count() > loads
        });
        let ok = spin(PATIENCE, || view.title() == title);
        assert!(ok, "{path}: the title {:?}, not {title:?}", view.title());
    };
    visit(&mut one, "/set", "cookie[set]");
    visit(&mut one, "/check", "cookie[sopen=1]");
    visit(&mut two, "/check", "cookie[]");
    assert_eq!(
        server.log(),
        [
            "GET /set HTTP/1.1 | ",
            "GET /check HTTP/1.1 | sopen=1",
            "GET /check HTTP/1.1 | ",
        ],
        "the view given the cookie sends it back (the control), the other view does not"
    );
    one.page.close();
    two.page.close();
}

fn follow(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let ctx = egui::Context::default();
    set_parent(&ctx, rig.parent());
    let site = Site::with(&[("/index.html", "text/html", QUADRANTS.as_bytes())]);
    let rect = egui::Rect::from_min_size(egui::pos2(40.0, 30.0), egui::vec2(160.0, 100.0));
    let mut web = Web::new(
        Content::Page {
            server: site.server(),
        },
        Settings::default(),
    )
    .expect("this process's engine, on its main thread");
    assert!(!web.scripts(), "a file view starts with scripts off");
    web.load("index.html");
    // What touches the WKWebView is in a pool of its own, so that nothing autoreleased keeps it.
    let (gone, pid) = autoreleasepool(|_| {
        frame(&ctx, Some(&mut web), rect, false);
        let view = rig.web_views().pop().expect("a WKWebView in winit's view");
        assert_eq!(rig.web_views().len(), 1);
        let f = view.frame();
        assert_eq!(
            (f.origin.x, f.origin.y, f.size.width, f.size.height),
            (40.0, 30.0, 160.0, 100.0)
        );
        assert!(!view.isHidden());
        assert!(MONITOR.with(|m| m.borrow().is_some()), "the monitor is on");
        let mut seen = vec![];
        wait("the page finished", PATIENCE, || {
            seen.extend(web.events());
            seen.contains(&Event::Finished)
        });
        // A frame that does not draw it.
        frame(&ctx, None, rect, false);
        assert!(view.isHidden(), "not drawn");
        frame(&ctx, Some(&mut web), rect, false);
        assert!(!view.isHidden(), "drawn again");
        // TP-4 (10 X6-regions): AppKit's hit test at its centre finds the page while it shows…
        let hit = rig.hit(rect.center());
        assert!(hit.isDescendantOf(&view), "the page is hit at its centre");
        // Something painted above it — the page holding the keyboard first.
        rig.window.makeFirstResponder(Some(&view));
        assert_eq!(web.keyboard(), Keyboard::Page);
        frame(&ctx, Some(&mut web), rect, true);
        frame(&ctx, Some(&mut web), rect, true);
        assert!(view.isHidden(), "under a layer above it");
        // …and, under the dialog, not the page.
        let hit = rig.hit(rect.center());
        assert!(
            !hit.isDescendantOf(&view),
            "under a dialog the page is not hit: {}",
            hit.class().name().to_string_lossy()
        );
        assert!(rig.host_has_keyboard(), "the keyboard came back first");
        frame(&ctx, Some(&mut web), rect, false);
        assert!(!view.isHidden());
        // Held unshown.
        web.set_shown(false);
        frame(&ctx, Some(&mut web), rect, false);
        assert!(view.isHidden(), "held unshown");
        web.set_shown(true);
        frame(&ctx, Some(&mut web), rect, false);
        assert!(!view.isHidden());
        // The screenshot hook.
        let shots = snapshots(&ctx);
        wait("the hook's picture", PATIENCE, || shots.ready());
        let pictures = shots.take();
        assert_eq!(pictures.len(), 1);
        assert_eq!(pictures[0].rect, rect);
        assert_eq!(colour_of(pictures[0].image[(10, 10)]), "red");
        // Closed: out of the window, the monitor off.
        let handles = handles(&view);
        drop(view);
        web.close();
        assert!(rig.web_views().is_empty(), "out of winit's view");
        assert!(
            MONITOR.with(|m| m.borrow().is_none()),
            "the monitor went with the last view"
        );
        handles
    });
    // Released, its web process gone.
    released(gone, pid);
    // Dropped, and torn down with its window.
    for teardown in [false, true] {
        let (gone, pid) = autoreleasepool(|_| {
            let server = site.server();
            let mut web = Web::new(Content::Page { server }, Settings::default()).unwrap();
            web.load("index.html");
            frame(&ctx, Some(&mut web), rect, false);
            let view = rig.web_views().pop().expect("a WKWebView");
            wait("loaded", PATIENCE, || {
                web.events().contains(&Event::Finished)
            });
            let handles = handles(&view);
            drop(view);
            if teardown {
                crate::gui::web::teardown(&ctx);
            } else {
                drop(web);
            }
            assert!(rig.web_views().is_empty());
            handles
        });
        released(gone, pid);
    }
    assert!(PAGES.with(|p| p.borrow().is_empty()), "no view is left");
}

fn stalled(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let ctx = egui::Context::default();
    set_parent(&ctx, rig.parent());
    let site = Site::with(&[("/index.html", "text/html", QUADRANTS.as_bytes())]);
    let rect = egui::Rect::from_min_size(egui::pos2(40.0, 30.0), egui::vec2(160.0, 100.0));
    let (stopped, (gone, pid)) = autoreleasepool(|_| {
        let server = site.server();
        let mut web = Web::new(Content::Page { server }, Settings::default()).unwrap();
        web.load("index.html");
        frame(&ctx, Some(&mut web), rect, false);
        let view = rig.web_views().pop().expect("a WKWebView");
        wait("loaded", PATIENCE, || {
            web.events().contains(&Event::Finished)
        });
        let handles = handles(&view);
        let stopped = Stopped::new(handles.1, Duration::from_secs(3));
        drop(view);
        drop(web);
        assert!(rig.web_views().is_empty());
        (stopped, handles)
    });
    released(gone, pid);
    let continued = stopped.continued();
    assert!(
        continued.is_some(),
        "the web process ended before it was continued: the stop held nothing"
    );
    println!(
        "stalled: stopped 3 s at its close, the web process ended within {} ms of its SIGCONT",
        continued.unwrap().elapsed().as_millis()
    );
}

fn keys(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let site = Site::with(&[("/index.html", "text/html", QUADRANTS.as_bytes())]);
    let mut view = rig.page(&engine, &site, false);
    view.show(&rig, rig.full());
    view.page.load(&view.host.url("index.html"));
    view.until("the page finished", |e| e.contains(&Event::Finished));
    let web = view.web();
    let focus = || {
        assert!(rig.window.makeFirstResponder(Some(&web)));
        assert!(view.page.page_has_keyboard());
    };
    let key = |code: u16, chars: &str, flags: NSEventModifierFlags, repeat: bool, down: bool| {
        rig.key(code, chars, flags, repeat, down)
    };
    let none = NSEventModifierFlags::empty();
    let cmd = NSEventModifierFlags::Command;

    // The page has the keyboard.
    focus();
    assert!(
        on_key(&key(0, "a", none, false, true)),
        "typing is the page's"
    );
    assert!(view.page.page_has_keyboard());
    assert!(
        on_key(&key(48, "\t", none, false, true)),
        "Tab is the page's"
    );
    assert!(
        on_key(&key(8, "c", cmd, false, true)),
        "Cmd+C is the page's"
    );
    assert!(view.page.page_has_keyboard());
    assert!(
        !on_key(&key(KEY_ESCAPE, "\u{1b}", none, false, true)),
        "Esc is consumed"
    );
    assert!(rig.host_has_keyboard(), "Esc took the keyboard back");
    // Another window's Esc events are its own: never taken for the held one's.
    let other = Rig::new(mtm);
    let other_esc = |repeat: bool, down: bool| other.key(KEY_ESCAPE, "\u{1b}", none, repeat, down);
    assert!(
        on_key(&other_esc(true, true)),
        "another window's repeat goes on"
    );
    assert!(
        on_key(&other_esc(false, false)),
        "another window's release goes on"
    );
    assert!(
        !on_key(&key(KEY_ESCAPE, "\u{1b}", none, true, true)),
        "its repeat too"
    );
    assert!(
        !on_key(&key(KEY_ESCAPE, "\u{1b}", none, false, false)),
        "and its release"
    );
    assert!(
        on_key(&key(KEY_ESCAPE, "\u{1b}", none, false, false)),
        "and only it"
    );
    for (code, chars, flags, what) in [
        (99, "\u{F706}", none, "F3"),
        (96, "\u{F708}", NSEventModifierFlags::Shift, "Shift+F5"),
        (13, "w", cmd, "Cmd+W"),
        (12, "q", cmd, "Cmd+Q"),
        (18, "1", cmd, "Cmd+1"),
    ] {
        focus();
        assert!(
            on_key(&key(code, chars, flags, false, true)),
            "{what} goes on"
        );
        assert!(rig.host_has_keyboard(), "{what} took the keyboard back");
    }
    focus();
    let cmd_shift = cmd | NSEventModifierFlags::Shift;
    assert!(on_key(&key(13, "w", cmd_shift, false, true)));
    assert!(view.page.page_has_keyboard(), "Shift+Cmd+W is the page's");
    // sopen has the keyboard: every key goes on, Esc included.
    rig.window.makeFirstResponder(Some(&rig.host));
    assert!(on_key(&key(KEY_ESCAPE, "\u{1b}", none, false, true)));
    assert!(on_key(&key(KEY_ESCAPE, "\u{1b}", none, false, false)));

    // Installed, AppKit runs it on what the application sends; removed, it does not.
    let app = NSApplication::sharedApplication(mtm);
    engine.monitor(true);
    focus();
    app.sendEvent(&key(96, "\u{F708}", none, false, true));
    assert!(
        rig.host_has_keyboard(),
        "the installed monitor took F5's keyboard back"
    );
    engine.monitor(false);
    focus();
    app.sendEvent(&key(96, "\u{F708}", none, false, true));
    assert!(
        view.page.page_has_keyboard(),
        "without the monitor nothing takes it back"
    );

    view.page.close();

    // A preview: its shield is hit, and its view never keeps the keyboard.
    let mut preview = rig.page(&engine, &site, true);
    let rect = egui::Rect::from_min_size(egui::pos2(50.0, 40.0), egui::vec2(200.0, 150.0));
    preview.show(&rig, rect);
    preview.page.load(&preview.host.url("index.html"));
    preview.until("the preview finished", |e| e.contains(&Event::Finished));
    let centre = egui::pos2(150.0, 115.0);
    assert!(is::<Shield>(&rig.hit(centre)), "the shield is hit");
    assert!(is::<HostView>(&rig.hit(egui::pos2(10.0, 10.0))));
    let pweb = preview.web();
    rig.window.makeFirstResponder(Some(&pweb));
    assert!(
        on_key(&key(0, "a", none, false, true)),
        "the key is sopen's"
    );
    assert!(
        rig.host_has_keyboard(),
        "a preview's view never keeps the keyboard"
    );
    // Handed over.
    preview.page.set_preview(false);
    let hit = rig.hit(centre);
    assert!(
        hit.isDescendantOf(&pweb),
        "the page is hit: {}",
        hit.class().name().to_string_lossy()
    );
    preview.page.close();
}

fn menu(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let outside = Http::start();
    let outside_link = format!("href='http://127.0.0.1:{}/linked'", outside.port);
    let page = MENU_PAGE.replace("href='/linked'", &outside_link);
    let site = Site::with(&[("/menu.html", "text/html", page.as_bytes())]);
    let mut view = rig.page(&engine, &site, false);
    view.show(&rig, rig.full());
    view.page.load(&view.host.url("menu.html"));
    view.until("the page finished", |e| e.contains(&Event::Finished));
    spin(0.3, || false);
    let web = view.web();
    let link = context_menu(&rig, &web, 70.0, "WKMenuItemIdentifierDownloadLinkedFile");
    let image = context_menu(&rig, &web, 210.0, "WKMenuItemIdentifierDownloadImage");
    // Open Link stays: it is a navigation, through the view's policy — refused, said, and
    // nothing reaches the server, not even a connection.
    let accepted = outside.accepted();
    context_menu(&rig, &web, 70.0, "WKMenuItemIdentifierOpenLink");
    let linked = format!("http://127.0.0.1:{}/linked", outside.port);
    view.until("Open Link refused", |e| {
        e.iter()
            .any(|e| matches!(e, Event::Refused { target, .. } if *target == linked))
    });
    view.page.close();
    spin(1.0, || false);
    let from_file_view = outside.log();
    println!(
        "menus: Open Link in a file view: {:?}; {} connections",
        view.seen
            .iter()
            .rev()
            .find(|e| matches!(e, Event::Refused { .. })),
        outside.accepted() - accepted
    );
    assert_eq!(outside.accepted(), accepted, "Open Link connected out");
    let origin = format!("http://127.0.0.1:{}", outside.port);
    let mut address = rig.address(&engine, &origin);
    address.show(&rig, rig.full());
    address.page.load(&format!("{origin}/links"));
    address.until("the address finished", |e| e.contains(&Event::Finished));
    spin(0.3, || false);
    let web = address.web();
    let in_address = context_menu(&rig, &web, 70.0, "WKMenuItemIdentifierDownloadLinkedFile");
    spin(2.0, || false);
    println!(
        "menus: the server saw {from_file_view:?} from the file view, {:?} in all",
        outside.log()
    );
    println!("menus: a file view's link {link:?}, its image {image:?}; an address window's link {in_address:?}");
    let has = |items: &[String], id: &str| items.iter().any(|i| i == id);
    assert!(has(&link, "WKMenuItemIdentifierCopyLink"), "{link:?}");
    assert!(has(&image, "WKMenuItemIdentifierCopyImage"), "{image:?}");
    assert!(
        has(&in_address, "WKMenuItemIdentifierCopyLink"),
        "{in_address:?}"
    );
    for dropped in DROPPED_MENU_ITEMS {
        for (what, items) in [("link", &link), ("image", &image), ("address", &in_address)] {
            assert!(!has(items, dropped), "{what} offers {dropped}: {items:?}");
        }
    }
    // Every item offered is one this test knows: a new one from a new WebKit is looked at —
    // whether it fetches or opens anything — before it is let through.
    let known = [
        "",
        "WKMenuItemIdentifierOpenLink",
        "WKMenuItemIdentifierCopyLink",
        "WKMenuItemIdentifierCopyImage",
        "WKMenuItemIdentifierCopySubject",
        "WKMenuItemIdentifierRevealImage",
        "WKMenuItemIdentifierShareMenu",
    ];
    for (what, items) in [("link", &link), ("image", &image), ("address", &in_address)] {
        let new: Vec<_> = items
            .iter()
            .filter(|i| !known.contains(&i.as_str()))
            .collect();
        assert!(
            new.is_empty(),
            "{what}'s menu has items not looked at: {new:?}"
        );
    }
    let log = outside.log();
    let downloaded = log.iter().any(|l| l.starts_with("GET /linked "));
    assert!(!downloaded, "a download reached the server: {log:?}");
    address.page.close();
}

/// The identifiers of the context menu `web` opens for a right click at `y` (its points, x 200),
/// its `then` item invoked first if it has one; WebKit's tracking ends at once.
fn context_menu(rig: &Rig, web: &WKWebView, y: f64, then: &'static str) -> Vec<String> {
    use objc2_app_kit::NSUserInterfaceItemIdentification;
    let seen: Rc<RefCell<Option<Vec<String>>>> = Rc::default();
    let into = seen.clone();
    MENU_HOOK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |menu: &NSMenu| {
            let ids: Vec<String> = menu
                .itemArray()
                .iter()
                .map(|item| {
                    item.identifier()
                        .map_or_else(String::new, |i| i.to_string())
                })
                .collect();
            if let Some(at) = ids.iter().position(|id| id == then) {
                menu.performActionForItemAtIndex(at as isize);
            }
            menu.cancelTrackingWithoutAnimation();
            *into.borrow_mut() = Some(ids);
        }));
    });
    let at = web.convertPoint_toView(NSPoint::new(200.0, y), None);
    let event = |kind| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            at,
            NSEventModifierFlags::empty(),
            0.0,
            rig.window.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
        .expect("a mouse event")
    };
    web.rightMouseDown(&event(NSEventType::RightMouseDown));
    wait("the context menu", PATIENCE, || seen.borrow().is_some());
    web.rightMouseUp(&event(NSEventType::RightMouseUp));
    MENU_HOOK.with(|hook| hook.borrow_mut().take());
    let ids = seen.borrow_mut().take().unwrap_or_default();
    ids
}

fn closing(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let outside = Http::start();
    let frames: String = (0..200)
        .map(|i| {
            format!(
                "{}%{{background-image:url(http://127.0.0.1:{}/a{i}.png)}}",
                f64::from(i) / 2.0,
                outside.port
            )
        })
        .collect();
    let page = format!(
        "<title>asking</title><style>@keyframes k{{{frames}}} \
         div{{width:300px;height:200px;animation:k 1s steps(200) infinite}}</style><div></div>"
    );
    let site = Site::with(&[("/asking.html", "text/html", page.as_bytes())]);
    let open = || {
        let mut view = rig.page(&engine, &site, false);
        view.show(&rig, rig.full());
        view.page.load(&view.host.url("asking.html"));
        view.until("the page keeps asking", |e| {
            e.iter().any(|e| matches!(e, Event::Blocked(n) if *n >= 5))
        });
        view
    };
    for round in 0..5 {
        let mut view = open();
        assert_eq!(outside.accepted(), 0, "{:?}", outside.log());
        view.page.close();
        spin(0.4, || false);
        assert_eq!(
            outside.accepted(),
            0,
            "through the close, round {round}: {:?}",
            outside.log()
        );
    }
    // Held past its close, by anything.
    let mut view = open();
    let held = view.web();
    view.page.close();
    let late = format!("<img src='http://127.0.0.1:{}/late.png'>", outside.port);
    // SAFETY: on the main thread.
    unsafe { held.loadHTMLString_baseURL(&NSString::from_str(&late), None) };
    spin(1.5, || false);
    assert_eq!(
        outside.accepted(),
        0,
        "a closed view, still held: {:?}",
        outside.log()
    );
    drop(held);
}

fn ats(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let server = Http::start();
    let port = server.port;
    for (what, url) in [
        ("an IP", format!("http://127.0.0.1:{port}/ip")),
        ("localhost", format!("http://localhost:{port}/localhost")),
        (
            "a dotted loopback name",
            format!("http://sopen.localhost:{port}/dotted"),
        ),
        ("a dotted name", "http://sopen-ats.invalid/".to_string()),
    ] {
        let mut view = rig.address(&engine, &url);
        view.show(&rig, rig.full());
        let start = Instant::now();
        view.page.load(&url);
        view.until(&url, |e| {
            e.iter()
                .any(|e| matches!(e, Event::Finished | Event::Failed(_)))
        });
        let ms = start.elapsed().as_millis();
        let outcome = view
            .seen
            .iter()
            .find_map(|e| match e {
                Event::Finished => Some("loaded".to_string()),
                Event::Failed(why) => Some(format!("failed: {why}")),
                _ => None,
            })
            .unwrap();
        println!("ATS plain http to {what} ({url}): {outcome} in {ms} ms");
        assert!(!outcome.contains("-1022"), "ATS refused {url}");
        match what {
            "a dotted name" => assert!(outcome.contains("-1003"), "{url}: {outcome}"),
            "a dotted loopback name" => {}
            _ => assert_eq!(outcome, "loaded", "{url}"),
        }
        view.page.close();
    }
    let log = server.log();
    assert!(log.iter().any(|l| l.starts_with("GET /ip ")), "{log:?}");
    assert!(
        log.iter().any(|l| l.starts_with("GET /localhost ")),
        "{log:?}"
    );
}

/// Which part of [`held`] a scenario runs (each in a child of its own, within its watchdog).
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeldPart {
    /// The page's own requests, the outside ones, navigations and clicks out.
    Base,
    /// WebTransport and WebRTC.
    Features,
    /// The probed vectors.
    Vectors,
    /// The context menu.
    Menu,
}

fn held(mtm: MainThreadMarker, part: HeldPart) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let outside = Http::start();
    let o = outside.port;
    let site = Origin::start(o);
    let p = site.port;
    let own = format!("http://127.0.0.1:{p}");
    let open = |rig: &Rig, content: Opened| {
        let (events, rx) = Events::new();
        let page = engine
            .open_page(Opening {
                content,
                preview: false,
                scripts: true,
                events,
            })
            .unwrap();
        let mut shown = Shown::new(page, Host::new(), rx);
        shown.show(rig, rig.full());
        shown
    };
    let mut view = open(
        &rig,
        Opened::Held {
            origin: own.clone(),
        },
    );
    // Its own store: nothing kept (09 §2.5).
    let store = unsafe { view.web().configuration().websiteDataStore() };
    assert!(
        !unsafe { store.isPersistent() },
        "a held view keeps nothing"
    );
    let step = |view: &mut Shown, path: &str, what: &str| {
        view.page.load(&format!("{own}{path}"));
        wait(what, PATIENCE, || {
            site.log()
                .iter()
                .any(|l| l.starts_with(&format!("GET {path} ")))
        });
        spin(1.5, || false);
        view.drain_events();
    };
    let reports = |site: &Origin| -> Vec<String> {
        site.log()
            .into_iter()
            .filter(|l| l.starts_with("GET /typeof-"))
            .collect()
    };
    let udp = Udp::bind(o);
    let mut blocked = None;
    if part == HeldPart::Base {
        view.page.load(&format!("{own}/page"));
        view.until("the page finished", |e| e.contains(&Event::Finished));
        wait("the page's own requests reach the origin", PATIENCE, || {
            let log = site.log();
            ["GET /own.css ", "GET /own-fetch ", "GET /own-ws "]
                .iter()
                .all(|want| log.iter().any(|l| l.starts_with(want)))
        });
        view.until("its outside requests blocked", |e| {
            e.iter().any(|e| matches!(e, Event::Blocked(n) if *n >= 4))
        });
        spin(1.5, || false);
        assert_eq!(outside.accepted(), 0, "the page: {:?}", outside.log());
        blocked = view.seen.iter().rev().find_map(|e| match e {
            Event::Blocked(n) => Some(*n),
            _ => None,
        });
        for (path, what) in [
            ("/form", "a form posted out"),
            ("/redirect", "a redirect of the main frame"),
            ("/image-redirect", "a redirect of an image"),
            ("/assign", "a script's location out"),
            ("/anchor", "a link out on the page"),
        ] {
            step(&mut view, path, what);
            assert_eq!(outside.accepted(), 0, "{what}: {:?}", outside.log());
        }
        // A click on a link out is refused by the policy and said, and — the held view's store
        // without server preconnect (`held_store`) — WebKit does not connect to the link's host
        // first: with preconnect on (the address window's store) it did, a bare connection, no
        // request (measured: one for a script's click).
        for (path, what) in [
            ("/click", "a script's click on a link out"),
            ("/detached", "a detached link's click"),
        ] {
            step(&mut view, path, what);
            assert_eq!(outside.accepted(), 0, "{what}: {:?}", outside.log());
        }
    }
    if part == HeldPart::Features {
        // WebTransport and WebRTC are off: in the page, a Worker and a subframe; nothing of theirs
        // reaches the other port, TCP or UDP (QUIC's datagrams counted there).
        step(
            &mut view,
            "/wt",
            "WebTransport from the page, a Worker and a subframe",
        );
        wait(
            "the page's, the frame's and the Worker's typeof",
            PATIENCE,
            || reports(&site).len() >= 3,
        );
        spin(2.0, || false);
        for report in reports(&site) {
            assert!(
                report.contains("wt=undefined") && report.contains("pc=undefined"),
                "{report}"
            );
        }
        assert_eq!(outside.accepted(), 0, "WebTransport: {:?}", outside.log());
        assert_eq!(udp.count(), 0, "WebTransport's QUIC datagrams");
    }
    if part == HeldPart::Vectors {
        // The vectors a reviewer probed, kept as guards.
        step(
            &mut view,
            "/vectors",
            "XHR, EventSource, beacons, workers and media",
        );
        wait("the workers' scripts", PATIENCE, || {
            let log = site.log();
            ["GET /v-worker.js ", "GET /v-shared.js ", "GET /sw.js "]
                .iter()
                .all(|want| log.iter().any(|l| l.starts_with(want)))
        });
        spin(3.0, || false);
        assert_eq!(outside.accepted(), 0, "the vectors: {:?}", outside.log());
        assert_eq!(udp.count(), 0);
    }
    if part == HeldPart::Menu {
        // No Share and no Search With in its context menu (a link's and an image's).
        step(&mut view, "/menu", "the menu page");
        let web = view.web();
        let held_menus = [
            context_menu(&rig, &web, 70.0, ""),
            context_menu(&rig, &web, 210.0, ""),
        ];
        println!("held: menus held {held_menus:?}");
        for ids in &held_menus {
            for gone in [
                "WKMenuItemIdentifierShareMenu",
                "WKMenuItemIdentifierSearchWeb",
            ] {
                assert!(!ids.iter().any(|id| id == gone), "{gone} in {ids:?}");
            }
        }
    }
    if part == HeldPart::Base {
        let bare = outside.accepted();
        let refused: Vec<&Event> = view
            .seen
            .iter()
            .filter(|e| matches!(e, Event::Refused { .. }))
            .collect();
        println!(
            "held: the origin's log {:?}; blocked {blocked:?}; refused {refused:?}; a click out: \
         {bare} bare connections, no request",
            site.log()
        );
        for (target, clicked) in [
            ("post", false),
            ("redirected", false),
            ("assigned", false),
            ("clicked", true),
            ("detached", true),
        ] {
            let target = format!("http://127.0.0.1:{o}/{target}");
            assert!(
                view.seen.contains(&Event::Refused {
                    target: target.clone(),
                    clicked
                }),
                "{target} refused and said: {:?}",
                view.seen
            );
        }
    }
    view.page.close();

    // The control: the same page in an address window (no list) gets its requests to a second
    // server of its own through.
    let fresh = Http::start();
    let control_site = Origin::start(fresh.port);
    let theirs = format!("http://127.0.0.1:{}", control_site.port);
    let mut control = open(
        &rig,
        Opened::Address {
            origin: theirs.clone(),
        },
    );
    if part == HeldPart::Base {
        control.page.load(&format!("{theirs}/page"));
        wait(
            "the control's requests reach the second server",
            PATIENCE,
            || fresh.log().len() >= 2,
        );
    }
    if part == HeldPart::Features {
        let fresh_udp = Udp::bind(fresh.port);
        let before = fresh.accepted();
        control.page.load(&format!("{theirs}/wt"));
        wait("the control's typeof", PATIENCE, || {
            reports(&control_site).len() >= 3
        });
        spin(2.0, || false);
        let control_reports = reports(&control_site);
        assert!(
            control_reports.iter().any(|r| !r.contains("wt=undefined")),
            "WebTransport is there without the switch: {control_reports:?}"
        );
        println!(
            "held: the control's WebTransport: {:?}; {} TCP connections, {} UDP datagrams to the \
         second server",
            control_reports,
            fresh.accepted() - before,
            fresh_udp.count()
        );
    }
    if part == HeldPart::Vectors {
        let before = fresh.accepted();
        control.page.load(&format!("{theirs}/vectors"));
        spin(4.0, || false);
        println!(
            "held: the control's vectors: {} connections: {:?}",
            fresh.accepted() - before,
            fresh.log()
        );
    }
    if part == HeldPart::Menu {
        control.page.load(&format!("{theirs}/menu"));
        control.until("the control's menu page", |e| {
            e.iter()
                .any(|e| matches!(e, Event::Document(at) if at.ends_with("/menu")))
        });
        spin(0.3, || false);
        let control_menu = context_menu(&rig, &control.web(), 70.0, "");
        assert!(
            control_menu
                .iter()
                .any(|id| id == "WKMenuItemIdentifierShareMenu"),
            "the control's menu has Share: {control_menu:?}"
        );
        println!("held: control menu {control_menu:?}");
    }
    control.page.close();
}

fn sealed(mtm: MainThreadMarker) {
    // As sopen's own `main` has it (std's start sets it; this child runs before that start, from
    // its initializer): a write to a connection or pipe the other end closed is an error, never
    // the process's end — the tunnel's copies write to both.
    // SAFETY: signal(2) with a constant disposition.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let origin = SwOrigin::start();
    // The relays' ssh: `nc` to the target `-W` names, as B's sshd would connect.
    let stub = std::env::temp_dir().join("nc-ssh");
    crate::testutil::write_stub(
        &stub,
        "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = -W ] && t=$2; shift; done\n\
         exec nc \"${t%:*}\" \"${t##*:}\"\n",
    );
    let tunnel = Tunnel::open(Spec {
        ssh: stub.into_os_string(),
        connection: vec![],
        dest: "b".into(),
        target: format!("127.0.0.1:{}", origin.port),
    })
    .unwrap();
    let port = tunnel.port();
    let woken = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = woken.clone();
    tunnel.on_end(move || flag.store(true, Ordering::SeqCst));
    let (read, write) = crate::spawn::pipe().unwrap();
    tunnel.watch_session(std::fs::File::from(read)).unwrap();
    let own = format!("http://127.0.0.1:{port}");
    let (events, rx) = Events::new();
    let page = engine
        .open_page(Opening {
            content: Opened::Held {
                origin: own.clone(),
            },
            preview: false,
            scripts: true,
            events,
        })
        .unwrap();
    let mut view = Shown::new(page, Host::new(), rx);
    view.show(&rig, rig.full());
    view.page.load(&format!("{own}/page"));
    view.until("the page finished", |e| e.contains(&Event::Finished));
    wait("every poller reaches the page's server", PATIENCE, || {
        let log = origin.log();
        [
            "GET /poll",
            "GET /w-poll",
            "GET /s-poll",
            "GET /ws",
            "GET /sw.js",
            "GET /sw-poll",
        ]
        .iter()
        .all(|want| log.iter().any(|l| l.starts_with(want)))
    });
    let title = view.title();
    // The session ends: `sopen B`'s pipe.
    drop(write);
    wait("the session's end", PATIENCE, || tunnel.ended());
    // The tunnel says it ended, then wakes the window: its thread may be between the two.
    wait("the window was woken", PATIENCE, || {
        woken.load(Ordering::SeqCst)
    });
    wait("the relays ended", PATIENCE, || tunnel.relays().is_empty());
    spin(0.5, || false);
    let before = origin.accepted();
    // No frame, no seal yet (a hidden window): the pollers go on, the port refuses.
    spin(3.0, || false);
    let unsealed = origin.accepted() - before;
    assert!(
        std::net::TcpListener::bind(("127.0.0.1", port)).is_err(),
        "the port stays the tunnel's"
    );
    // The seal (the window's logic), then a reload and a load asked of the view.
    view.page.seal();
    assert!(view.log().contains(&Glue::Sealed), "{:?}", view.log());
    view.page.reload();
    view.page.load(&format!("{own}/page"));
    spin(2.0, || false);
    view.drain_events();
    println!(
        "sealed: after the session's end, {unsealed} connections reached the page's server \
         before the seal, {} in all; its log {:?}",
        origin.accepted() - before,
        origin.log()
    );
    assert_eq!(origin.accepted(), before, "relayed after the end");
    assert_eq!(view.title(), title, "the page stays as it was");
    assert!(
        view.seen.contains(&Event::Refused {
            target: format!("{own}/page"),
            clicked: false
        }),
        "the load asked after the seal is refused and said: {:?}",
        view.seen
    );
    view.page.close();
    // The window's close: the tunnel goes, nothing listens on the port.
    drop(tunnel);
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
        "nothing listens once the window closed"
    );
}

/// A held page behind a real tunnel (its relays a stand-in ssh, `nc`, to the page's server),
/// polling every way it can.
struct Tunnelled {
    tunnel: Tunnel,
    port: u16,
    view: Shown,
}

impl Tunnelled {
    fn open(rig: &Rig, engine: &WebKit) -> Self {
        // As in [`sealed`]: a write to a closed connection is an error, not this process's end.
        // SAFETY: signal(2) with a constant disposition.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
        let origin = SwOrigin::start();
        let stub = std::env::temp_dir().join("nc-ssh");
        crate::testutil::write_stub(
            &stub,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = -W ] && t=$2; shift; done\n\
             exec nc \"${t%:*}\" \"${t##*:}\"\n",
        );
        let tunnel = Tunnel::open(Spec {
            ssh: stub.into_os_string(),
            connection: vec![],
            dest: "b".into(),
            target: format!("127.0.0.1:{}", origin.port),
        })
        .unwrap();
        let port = tunnel.port();
        let own = format!("http://127.0.0.1:{port}");
        let (events, rx) = Events::new();
        let page = engine
            .open_page(Opening {
                content: Opened::Held {
                    origin: own.clone(),
                },
                preview: false,
                scripts: true,
                events,
            })
            .unwrap();
        let mut view = Shown::new(page, Host::new(), rx);
        view.show(rig, rig.full());
        view.page.load(&format!("{own}/page"));
        view.until("the page finished", |e| e.contains(&Event::Finished));
        wait("every poller reaches the page's server", PATIENCE, || {
            let log = origin.log();
            ["GET /poll", "GET /w-poll", "GET /s-poll", "GET /sw-poll"]
                .iter()
                .all(|want| log.iter().any(|l| l.starts_with(want)))
        });
        Tunnelled { tunnel, port, view }
    }
}

/// The view's web process and the network process it uses (WebKit's own word, for these tests).
fn web_and_network(view: &WKWebView) -> (i32, i32) {
    // SAFETY: this WebKit answers both, on the main thread.
    let pids: (i32, i32) = unsafe {
        let store = view.configuration().websiteDataStore();
        (
            msg_send![view, _webProcessIdentifier],
            msg_send![&*store, _networkProcessIdentifier],
        )
    };
    assert!(pids.0 > 0 && pids.1 > 0, "a web and a network process");
    pids
}

/// Which of WebKit's processes [`closing_held`] stops at the close.
#[derive(Clone, Copy)]
enum Stop {
    Network,
    Web,
}

/// The window's close, in its order (round 4): a held page behind a real tunnel polling every
/// way it can; the view closes (sealed as it goes), then the tunnel ([`close_tunnel`], as the run
/// ends it); a listener of the test's takes the port at once and, for 3 s, nothing reaches it —
/// with one of WebKit's processes stopped at the close (`stop`) and continued once the port is the
/// test's.
fn closing_held(mtm: MainThreadMarker, stop: Option<Stop>) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let Tunnelled {
        tunnel,
        port,
        mut view,
    } = Tunnelled::open(&rig, &engine);
    let (web, network) = web_and_network(&view.web());
    // Longer than the scenario needs it, shorter than its watchdog.
    let stall = Duration::from_secs(45);
    let stopped = stop.map(|stop| match stop {
        Stop::Network => {
            let stopped = Stopped::new(network, stall);
            // The page asks for something while it is stopped: on its way, not carried out.
            let asked = Rc::new(Cell::new(false));
            let into = asked.clone();
            let done = RcBlock::new(move |_: *mut AnyObject, _: *mut NSError| into.set(true));
            let script = "fetch('/late').catch(()=>0);\
                          new WebSocket('ws://'+location.host+'/late-ws');1";
            // SAFETY: a script for the test's own page; the block runs on the main thread.
            unsafe {
                view.web()
                    .evaluateJavaScript_completionHandler(&NSString::from_str(script), Some(&done));
            }
            wait("the page asked", PATIENCE, || asked.get());
            stopped
        }
        Stop::Web => {
            let stopped = Stopped::new(web, stall);
            // Two of the page's 200 ms polls: each of its pollers is due when it is continued.
            spin(0.4, || false);
            stopped
        }
    });
    if let Some(stopped) = &stopped {
        assert!(stopped.is_stopped(), "stopped at the close");
    }
    let start = Instant::now();
    view.page.close();
    assert!(view.log().contains(&Glue::Sealed), "sealed as it closed");
    close_tunnel(tunnel);
    let took = start.elapsed();
    let rebound = Http::bind(port);
    let left = stopped.as_ref().is_some_and(|stopped| alive(stopped.pid));
    // Continued, if it is still there.
    drop(stopped);
    spin(3.0, || false);
    println!(
        "closing: the port free {:.1} ms after the close began; at the rebound port: {} \
         connections {:?}; the stopped process still there: {left}",
        took.as_secs_f64() * 1000.0,
        rebound.accepted(),
        rebound.log()
    );
    assert_eq!(rebound.accepted(), 0, "{:?}", rebound.log());
    assert!(!left, "the stopped process outlived the port");
    LIST.with(|l| l.set(List::WebKits));
    assert_eq!(
        listed().as_deref(),
        Some(&[][..]),
        "no process of WebKit's is left, none was started again"
    );
}

/// A held view's close with another view open in the same process (the test's own case: sopen has
/// one view in a run that shows a page from a session).
fn closing_beside(mtm: MainThreadMarker) {
    let rig = Rig::new(mtm);
    let engine = WebKit::start(mtm);
    let site = Site::with(&[("/index.html", "text/html", QUADRANTS.as_bytes())]);
    let mut other = rig.page(&engine, &site, false);
    other.show(&rig, rig.full());
    let index = other.host.url("index.html");
    other.page.load(&index);
    other.until("the other page finished", |e| e.contains(&Event::Finished));
    let theirs = web_and_network(&other.web());
    let Tunnelled {
        tunnel,
        port,
        mut view,
    } = Tunnelled::open(&rig, &engine);
    let (web, network) = web_and_network(&view.web());
    assert!(web != theirs.0, "a web process of its own");
    assert_eq!(network, theirs.1, "the network process is every view's");
    // Past the wait's bound: the port as another program finds it, then the network process ends.
    let later = std::thread::spawn(move || {
        std::thread::sleep(HELD_WAIT + Duration::from_secs(1));
        let bound = std::net::TcpListener::bind(("127.0.0.1", port)).is_ok();
        let mut got = vec![];
        let refused = std::net::TcpStream::connect(("127.0.0.1", port)).and_then(|mut c| {
            c.set_read_timeout(Some(Duration::from_secs(10)))?;
            c.read_to_end(&mut got)
        });
        let there = alive(network);
        // SAFETY: a signal to the scenario's own network process.
        unsafe { libc::kill(network, libc::SIGKILL) };
        (bound, refused.map_err(|e| e.kind()), got, there)
    });
    let start = Instant::now();
    view.page.close();
    // A quit's wait, inside the window's own callback: the main loop is not turned there, the
    // window left as it is.
    let gone = crate::gui::web::held_gone(Duration::from_millis(50), false);
    assert!(!gone, "gone, with the network process there");
    assert!(rig.window.isVisible());
    close_tunnel(tunnel);
    let took = start.elapsed();
    let (bound, refused, got, there) = later.join().unwrap();
    println!("closing: beside another view the port was kept {took:?}");
    assert!(
        !bound,
        "the port was free while WebKit's processes were there"
    );
    // Accepted and reset, the connect itself or the read after it seeing that.
    let reset = std::io::ErrorKind::ConnectionReset;
    assert!(
        refused == Ok(0) || refused == Err(reset),
        "the port refuses: {refused:?}"
    );
    assert!(got.is_empty(), "nothing sent back: {got:?}");
    assert!(took > HELD_WAIT, "{took:?}");
    assert!(!rig.window.isVisible(), "ordered out before the wait");
    assert!(!alive(web), "the held view's web process is gone");
    assert!(there, "the network process was left to the other view");
    assert!(
        std::net::TcpListener::bind(("127.0.0.1", port)).is_ok(),
        "the port went once that process had"
    );
    assert_eq!(web_and_network(&other.web()).0, theirs.0, "the other's");
    assert!(alive(theirs.0));
    // The other view goes on: it loads its page again.
    let before = other.count(&Event::Finished);
    other.page.reload();
    other.until("the other page loaded again", |e| {
        e.iter().filter(|e| **e == Event::Finished).count() > before
    });
    assert_eq!(other.count(&Event::ProcessEnded), 0);
    other.page.close();
}

// ---------------------------------------------------------------------------------------------
// The child's stage.

/// What a test page is: four colours at its corners, its title.
const QUADRANTS: &str = "<!doctype html><title>sopen page</title>\
    <link rel=stylesheet href=style.css>\
    <div style='position:fixed;left:0;top:0;width:50%;height:50%;background:#f00'></div>\
    <div style='position:fixed;right:0;top:0;width:50%;height:50%;background:#0f0'></div>\
    <div style='position:fixed;left:0;bottom:0;width:50%;height:50%;background:#00f'></div>\
    <div style='position:fixed;right:0;bottom:0;width:50%;height:50%;background:#ff0'></div>";

/// A page with a link on its first 140 points and an image on the next 140.
const MENU_PAGE: &str = "<title>menu</title>\
    <a href='/linked' style='display:block;font-size:60px;height:140px'>LINK</a>\
    <img style='display:block;width:400px;height:140px' \
    src='data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAICRAEAOw=='>";

/// A page whose script, when it runs, retitles it.
const JS_PAGE: &str = "<title>before</title><script>document.title = 'ran'</script>";

/// The first of two pieces of [`stops`]'s last page.
const WINDOW_PIECE: usize = 128 * 1024;

define_class!(
    /// The stand-in for winit's view: flipped, as winit's is, and able to take the keyboard.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "SopenTestHostView"]
    struct HostView;

    impl HostView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }
    }
);

/// The app's window, borderless and off every screen, its content view the host.
struct Rig {
    window: Retained<NSWindow>,
    host: Retained<HostView>,
}

impl Rig {
    fn new(mtm: MainThreadMarker) -> Self {
        let size = NSSize::new(400.0, 300.0);
        let frame = NSRect::new(NSPoint::new(-30000.0, -30000.0), size);
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        let bounds = NSRect::new(NSPoint::new(0.0, 0.0), size);
        let host: Retained<HostView> =
            unsafe { msg_send![HostView::alloc(mtm), initWithFrame: bounds] };
        window.setContentView(Some(&host));
        window.orderFrontRegardless();
        Rig { window, host }
    }

    /// The window's handle, as the shell gives it.
    fn parent(&self) -> Parent {
        Parent::AppKit(NonNull::new(Retained::as_ptr(&self.host) as *mut c_void).unwrap())
    }

    fn scale(&self) -> f64 {
        self.window.backingScaleFactor()
    }

    fn full(&self) -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0))
    }

    fn page(&self, engine: &WebKit, site: &Site, preview: bool) -> Shown {
        let (events, rx) = Events::new();
        let host = Host::new();
        let page = engine
            .open_page(Opening {
                content: Opened::Page {
                    host: host.clone(),
                    server: site.server(),
                },
                preview,
                scripts: false,
                events,
            })
            .unwrap();
        Shown::new(page, host, rx)
    }

    fn address(&self, engine: &WebKit, origin: &str) -> Shown {
        let (events, rx) = Events::new();
        let page = engine
            .open_page(Opening {
                content: Opened::Address {
                    origin: origin.to_string(),
                },
                preview: false,
                scripts: true,
                events,
            })
            .unwrap();
        Shown::new(page, Host::new(), rx)
    }

    /// The WKWebViews in the host, in order.
    fn web_views(&self) -> Vec<Retained<WKWebView>> {
        self.host
            .subviews()
            .iter()
            .filter_map(|v| v.downcast::<WKWebView>().ok())
            .collect()
    }

    fn host_has_keyboard(&self) -> bool {
        self.window.firstResponder().is_some_and(|r| {
            std::ptr::eq(
                Retained::as_ptr(&r).cast::<HostView>(),
                Retained::as_ptr(&self.host),
            )
        })
    }

    /// The view AppKit's hit test finds at `at` (the host's points).
    fn hit(&self, at: egui::Pos2) -> Retained<NSView> {
        let point = NSPoint::new(f64::from(at.x), f64::from(at.y));
        let sup = unsafe { self.host.superview() }.expect("the window's frame view");
        let point = self.host.convertPoint_toView(point, Some(&sup));
        sup.hitTest(point).expect("something is hit")
    }

    /// A key event of the window.
    fn key(
        &self,
        code: u16,
        chars: &str,
        flags: NSEventModifierFlags,
        repeat: bool,
        down: bool,
    ) -> Retained<NSEvent> {
        let chars = NSString::from_str(chars);
        let kind = if down {
            NSEventType::KeyDown
        } else {
            NSEventType::KeyUp
        };
        NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            kind,
            NSPoint::new(0.0, 0.0),
            flags,
            0.0,
            self.window.windowNumber(),
            None,
            &chars,
            &chars,
            repeat,
            code,
        )
        .expect("a key event")
    }
}

/// A view of the engine's, drawn at a rect, and what it said.
struct Shown {
    page: Page,
    host: Host,
    events: Receiver<Event>,
    seen: Vec<Event>,
}

impl Shown {
    fn new(page: Page, host: Host, events: Receiver<Event>) -> Self {
        Shown {
            page,
            host,
            events,
            seen: vec![],
        }
    }

    fn show(&mut self, rig: &Rig, rect: egui::Rect) {
        self.page.attach(rig.parent());
        self.page.place(rect, rig.scale() as f32);
        self.page.set_hidden(false);
    }

    fn web(&self) -> Retained<WKWebView> {
        self.page.inner().web().expect("open")
    }

    fn log(&self) -> Vec<Glue> {
        self.page.inner().log.borrow().clone()
    }

    fn title(&self) -> String {
        unsafe { self.web().title() }.map_or_else(String::new, |t| t.to_string())
    }

    fn drain_events(&mut self) {
        self.seen.extend(self.events.try_iter());
    }

    fn count(&mut self, event: &Event) -> usize {
        self.drain_events();
        self.seen.iter().filter(|e| *e == event).count()
    }

    /// Until what it said so far passes `done`.
    fn until(&mut self, what: &str, mut done: impl FnMut(&[Event]) -> bool) {
        let ok = spin(PATIENCE, || {
            self.seen.extend(self.events.try_iter());
            done(&self.seen)
        });
        assert!(ok, "{what}: {:?}", self.seen);
    }

    fn snapshot(&mut self) -> Option<egui::ColorImage> {
        let got: Rc<RefCell<Option<Option<egui::ColorImage>>>> = Rc::default();
        let into = got.clone();
        self.page
            .snapshot(Box::new(move |picture| *into.borrow_mut() = Some(picture)));
        wait("the snapshot", PATIENCE, || got.borrow().is_some());
        let picture = got.borrow_mut().take().flatten();
        picture
    }
}

/// One frame of a window drawing `web` (or not) at `rect`, with a layer painted over it (`over`),
/// and the shell's after-frame step.
fn frame(ctx: &egui::Context, web: Option<&mut Web>, rect: egui::Rect, over: bool) {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(400.0, 300.0),
        )),
        ..Default::default()
    };
    let mut web = web;
    let mut out = ctx.run_ui(raw, |ui| {
        if let Some(web) = web.as_mut() {
            web.ui(ui, rect);
        }
        if over {
            egui::Area::new(egui::Id::unique("over the page"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.center())
                .show(ui.ctx(), |ui| {
                    ui.label("a dialog");
                });
        }
        after_pass(ui.ctx());
    });
    out.textures_delta.clear();
}

/// A weak reference to `view` and its web content process (WebKit's own word, for this test).
fn handles(view: &WKWebView) -> (ObjcWeak<WKWebView>, i32) {
    let pid: i32 = unsafe { msg_send![view, _webProcessIdentifier] };
    assert!(pid > 0, "a web process");
    (ObjcWeak::new(view), pid)
}

/// The view is released and its web process ends (09 WV-L1): each waited for, a view or a process
/// that stays fails at [`PATIENCE`]. WV-L1's 2 s is the time printed — what a machine at rest
/// takes — not a bound: a loaded machine holds the web process past it and decides a race.
fn released(view: ObjcWeak<WKWebView>, pid: i32) {
    wait("the WKWebView released", PATIENCE, || view.load().is_none());
    let start = Instant::now();
    wait("its web process ended", PATIENCE, || !alive(pid));
    println!(
        "closed: released, its web process ended {} ms later",
        start.elapsed().as_millis()
    );
}

/// A process stopped (SIGSTOP), as a loaded machine can hold one, and continued (SIGCONT) by a
/// thread `stall` later — or at once when this is dropped first, e.g. on a panic, so a scenario
/// that panics leaves no process stopped.
struct Stopped {
    pid: i32,
    thread: Option<std::thread::JoinHandle<Option<Instant>>>,
}

impl Stopped {
    fn new(pid: i32, stall: Duration) -> Self {
        println!("{STOPPED}{pid}");
        // SAFETY: a signal to the scenario's own web process.
        let sent = unsafe { libc::kill(pid, libc::SIGSTOP) };
        assert_eq!(sent, 0, "SIGSTOP: {}", std::io::Error::last_os_error());
        // Started after the stop, so its `stall` cannot end before the stop is sent.
        let thread = std::thread::Builder::new()
            .spawn(move || {
                std::thread::sleep(stall);
                let held = alive(pid);
                if held {
                    // SAFETY: as above; only while a process is there.
                    unsafe { libc::kill(pid, libc::SIGCONT) };
                }
                held.then(Instant::now)
            })
            .unwrap_or_else(|e| {
                // SAFETY: as above; no thread will continue it.
                unsafe { libc::kill(pid, libc::SIGCONT) };
                panic!("a thread to continue the stopped process: {e}")
            });
        Stopped {
            pid,
            thread: Some(thread),
        }
    }

    /// Whether the process is stopped now, as `ps` says it.
    fn is_stopped(&self) -> bool {
        let ps = std::process::Command::new("/bin/ps")
            .args(["-o", "state=", "-p", &self.pid.to_string()])
            .output()
            .unwrap();
        ps.stdout.trim_ascii_start().starts_with(b"T")
    }

    /// When the thread continued the process, if it was still there then (the stop held it).
    fn continued(mut self) -> Option<Instant> {
        self.thread.take().and_then(|t| t.join().unwrap())
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        // A finished thread has continued the process, or found it gone.
        if self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
            // SAFETY: as in `new`.
            unsafe { libc::kill(self.pid, libc::SIGCONT) };
        }
    }
}

/// The main run loop, turned until `done` or `secs` passed; whether `done`.
fn spin(secs: f64, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        autoreleasepool(|_| unsafe {
            let until = NSDate::dateWithTimeIntervalSinceNow(0.005);
            NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &until);
        });
    }
}

fn wait(what: &str, secs: f64, done: impl FnMut() -> bool) {
    assert!(spin(secs, done), "{what}: not within {secs} s");
}

/// No call on `id` after its stop, and the stop came.
fn assert_no_call_after_stop(log: &[Glue], id: RequestId) {
    let stop = log
        .iter()
        .position(|g| *g == Glue::Stop(id))
        .expect("the stop");
    let after: Vec<_> = log[stop..]
        .iter()
        .filter(|g| matches!(g, Glue::Call(i, _) if *i == id))
        .collect();
    assert!(
        after.is_empty(),
        "calls after the stop: {after:?} in {log:?}"
    );
}

/// Whether `view` is a `T`.
fn is<T: ClassType>(view: &NSView) -> bool {
    view.isKindOfClass(T::class())
}

/// The colour name of a pixel of a test page.
fn colour_of(c: egui::Color32) -> &'static str {
    let [r, g, b, _] = c.to_array();
    let (hi, lo) = (|v: u8| v > 180, |v: u8| v < 90);
    match (hi(r), hi(g), hi(b), lo(r), lo(g), lo(b)) {
        (true, _, _, _, true, true) => "red",
        (_, true, _, true, _, true) => "green",
        (_, _, true, true, true, _) => "blue",
        (true, true, _, _, _, true) => "yellow",
        (true, true, true, _, _, _) => "white",
        _ => "other",
    }
}

/// An HTML page of `len` bytes.
fn big_page(len: usize) -> Vec<u8> {
    let mut page = b"<!doctype html><title>big</title><p>".to_vec();
    page.resize(len, b'x');
    page
}

/// The pid of a process that has ended.
fn dead_pid() -> u32 {
    let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    child.wait().unwrap();
    child.id()
}

// ---------------------------------------------------------------------------------------------
// The test's page server and its outside HTTP server.

/// What the page server was told.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Said {
    Start(RequestId, String),
    Stop(RequestId),
}

#[derive(Default)]
struct SiteState {
    files: HashMap<String, (&'static str, Vec<u8>)>,
    /// Paths whose requests are kept for the scenario to answer.
    hold: Vec<String>,
    held: Vec<(Request, Reply)>,
    said: Vec<Said>,
}

/// A page server answering from memory at once, or keeping a request for the scenario.
#[derive(Clone, Default)]
struct Site(Arc<Mutex<SiteState>>);

impl Site {
    fn with(files: &[(&str, &'static str, &[u8])]) -> Self {
        let site = Site::default();
        site.0.lock().unwrap().files = files
            .iter()
            .map(|(path, mime, bytes)| (path.to_string(), (*mime, bytes.to_vec())))
            .collect();
        site
    }

    fn hold(&self, path: &str) {
        self.0.lock().unwrap().hold.push(path.to_string());
    }

    fn server(&self) -> Box<dyn Server> {
        Box::new(self.clone())
    }

    fn said(&self) -> Vec<Said> {
        self.0.lock().unwrap().said.clone()
    }

    fn starts(&self, path: &str) -> usize {
        self.said()
            .iter()
            .filter(|s| matches!(s, Said::Start(_, p) if p == path))
            .count()
    }

    fn started(&self, path: &str) -> Option<RequestId> {
        self.said().iter().rev().find_map(|s| match s {
            Said::Start(id, p) if p == path => Some(*id),
            _ => None,
        })
    }

    fn last_start(&self, path: &str) -> RequestId {
        self.started(path).expect("started")
    }

    fn stopped(&self, id: RequestId) -> bool {
        self.said().contains(&Said::Stop(id))
    }

    /// The kept request for `path`, once WebKit asked for it.
    fn take_held(&self, path: &str) -> (RequestId, Reply) {
        let mut got = None;
        wait(&format!("WebKit asks for {path}"), PATIENCE, || {
            let mut state = self.0.lock().unwrap();
            if let Some(at) = state.held.iter().position(|(r, _)| r.path == path) {
                let (request, reply) = state.held.remove(at);
                got = Some((request.id, reply));
            }
            got.is_some()
        });
        got.unwrap()
    }
}

impl Server for Site {
    fn start(&mut self, request: Request, reply: Reply) {
        let mut state = self.0.lock().unwrap();
        state
            .said
            .push(Said::Start(request.id, request.path.clone()));
        if state.hold.contains(&request.path) {
            state.held.push((request, reply));
            return;
        }
        let file = state.files.get(&request.path).cloned();
        drop(state);
        match file {
            Some((mime, bytes)) => {
                let mut body = reply.head(Head::whole(mime, bytes.len() as u64));
                body.data(bytes).unwrap();
                body.done().unwrap();
            }
            None => reply.head(Head::not_found()).done().unwrap(),
        }
    }

    fn stop(&mut self, id: RequestId) {
        self.0.lock().unwrap().said.push(Said::Stop(id));
    }

    fn credit(&mut self, _id: RequestId) {}
}

/// An HTTP server on 127.0.0.1 that logs every connection it accepts (at the accept, a request
/// or not) and each request's first line and cookie: `/set` sets a cookie, every page's title
/// says the cookie it was sent.
struct Http {
    port: u16,
    accepted: Arc<AtomicUsize>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Http {
    fn start() -> Self {
        Http::bind(0)
    }

    /// [`Http::start`] on `port` of 127.0.0.1 (0: any).
    fn bind(port: u16) -> Self {
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let log = Arc::new(Mutex::new(vec![]));
        let (count, lines) = (accepted.clone(), log.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                count.fetch_add(1, Ordering::SeqCst);
                let lines = lines.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let Some(first) = head.lines().next().filter(|l| !l.is_empty()) else {
                        return;
                    };
                    let cookie = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Cookie: ").or(l.strip_prefix("cookie: ")))
                        .unwrap_or("")
                        .to_string();
                    lines.lock().unwrap().push(format!("{first} | {cookie}"));
                    let set = if first.starts_with("GET /set ") {
                        "Set-Cookie: sopen=1; Path=/\r\n"
                    } else {
                        ""
                    };
                    let body = if first.starts_with("GET /js ") {
                        JS_PAGE.to_string()
                    } else if first.starts_with("GET /links ") {
                        MENU_PAGE.to_string()
                    } else if set.is_empty() {
                        format!("<title>cookie[{cookie}]</title>")
                    } else {
                        "<title>cookie[set]</title>".to_string()
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{set}Content-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        Http {
            port,
            accepted,
            log,
        }
    }

    fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// The tunnel's stand-in for [`held`]: an HTTP server on 127.0.0.1 whose pages ask the second
/// server at `other` for everything a page can, logging each request's first line (and a
/// WebSocket's upgrade, answered by a close).
struct Origin {
    port: u16,
    log: Arc<Mutex<Vec<String>>>,
}

impl Origin {
    fn start(other: u16) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let lines = log.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let lines = lines.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let Some(first) = head.lines().next().filter(|l| !l.is_empty()) else {
                        return;
                    };
                    lines.lock().unwrap().push(first.to_string());
                    let path = first.split(' ').nth(1).unwrap_or("/").to_string();
                    let out = format!("http://127.0.0.1:{other}");
                    let (status, kind, body) = match path.as_str() {
                        "/page" => (
                            "200 OK",
                            "text/html",
                            format!(
                                "<title>held</title><link rel=stylesheet href=/own.css>\
                                 <img src='{out}/i.png'><link rel=stylesheet href='{out}/s.css'>\
                                 <iframe src='{out}/f.html'></iframe>\
                                 <link rel=preconnect href='{out}/'>\
                                 <link rel=prefetch href='{out}/pf'>\
                                 <script>fetch('/own-fetch');fetch('{out}/fetch').catch(()=>0);\
                                 new WebSocket('ws://127.0.0.1:{port}/own-ws');\
                                 try{{new WebSocket('ws://127.0.0.1:{other}/ws')}}catch(e){{}}\
                                 </script>"
                            ),
                        ),
                        "/form" => (
                            "200 OK",
                            "text/html",
                            format!(
                                "<form method=post action='{out}/post'><input name=a value=b>\
                                 </form><script>document.forms[0].submit()</script>"
                            ),
                        ),
                        "/click" => (
                            "200 OK",
                            "text/html",
                            format!("<a id=a href='{out}/clicked'>x</a><script>a.click()</script>"),
                        ),
                        "/anchor" => (
                            "200 OK",
                            "text/html",
                            format!("<a id=a href='{out}/anchor'>x</a>"),
                        ),
                        "/assign" => (
                            "200 OK",
                            "text/html",
                            format!("<script>location.href='{out}/assigned'</script>"),
                        ),
                        "/detached" => (
                            "200 OK",
                            "text/html",
                            format!(
                                "<script>let a=document.createElement('a');\
                                 a.href='{out}/detached';a.click()</script>"
                            ),
                        ),
                        "/image-redirect" => (
                            "200 OK",
                            "text/html",
                            "<img src=/to-outside.png>".to_string(),
                        ),
                        "/redirect" | "/to-outside.png" | "/to-outside.mp4" => {
                            ("302 Found", "text/plain", String::new())
                        }
                        "/wt" => (
                            "200 OK",
                            "text/html",
                            format!(
                                "<title>wt</title><iframe src=/wt-frame.html></iframe>\
                                 <script>{}new Worker('/wt-worker.js')</script>",
                                wt_script("page", other)
                            ),
                        ),
                        "/wt-frame.html" => (
                            "200 OK",
                            "text/html",
                            format!("<script>{}</script>", wt_script("frame", other)),
                        ),
                        "/wt-worker.js" => (
                            "200 OK",
                            "application/javascript",
                            wt_script("worker", other),
                        ),
                        "/vectors" => ("200 OK", "text/html", vectors(other)),
                        "/v-worker.js" => (
                            "200 OK",
                            "application/javascript",
                            format!(
                                "try{{importScripts('{out}/imported.js')}}catch(e){{}}\
                                 fetch('{out}/worker-fetch').catch(()=>0);"
                            ),
                        ),
                        "/v-shared.js" => (
                            "200 OK",
                            "application/javascript",
                            format!("fetch('{out}/shared-fetch').catch(()=>0);"),
                        ),
                        "/sw.js" => (
                            "200 OK",
                            "application/javascript",
                            format!(
                                "self.addEventListener('install',e=>{{\
                                 fetch('{out}/sw-install').catch(()=>0);self.skipWaiting()}});\
                                 self.addEventListener('activate',e=>{{\
                                 fetch('{out}/sw-activate').catch(()=>0);\
                                 e.waitUntil(self.clients.claim())}});\
                                 self.addEventListener('fetch',e=>{{\
                                 e.waitUntil(fetch('{out}/sw-fetch').catch(()=>0))}});"
                            ),
                        ),
                        "/menu" => ("200 OK", "text/html", MENU_PAGE.to_string()),
                        "/hls.m3u8" => (
                            "200 OK",
                            "application/vnd.apple.mpegurl",
                            format!(
                                "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=100000\n{out}/variant.m3u8\n"
                            ),
                        ),
                        "/media.m3u8" => (
                            "200 OK",
                            "application/vnd.apple.mpegurl",
                            format!(
                                "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n\
                                 #EXT-X-KEY:METHOD=AES-128,URI=\"{out}/key\"\n\
                                 #EXTINF:10,\n{out}/segment.ts\n#EXT-X-ENDLIST\n"
                            ),
                        ),
                        _ => ("200 OK", "text/css", String::new()),
                    };
                    let location = match status {
                        "302 Found" => format!("Location: {out}/redirected\r\n"),
                        _ => String::new(),
                    };
                    let policy = match path.as_str() {
                        "/vectors" => format!(
                            "Content-Security-Policy: img-src 'self'; report-uri {out}/csp-report\r\n"
                        ),
                        _ => String::new(),
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{location}{policy}\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        Origin { port, log }
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// The page's server of [`sealed`], behind the tunnel: an HTTP server on 127.0.0.1 counting every
/// connection it accepts and logging each request's first line. `/page` polls `/poll` and opens a
/// WebSocket (`/ws`, answered and closed), a Worker polling `/w-poll`, a SharedWorker polling
/// `/s-poll` and a service worker (`/sw.js`: it polls `/sw-poll`, passes the page's fetches on,
/// and the page asks it to update every 500 ms).
struct SwOrigin {
    port: u16,
    accepted: Arc<AtomicUsize>,
    log: Arc<Mutex<Vec<String>>>,
}

impl SwOrigin {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let (count, lines) = (accepted.clone(), log.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                count.fetch_add(1, Ordering::SeqCst);
                let lines = lines.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let Some(first) = head.lines().next().filter(|l| !l.is_empty()) else {
                        return;
                    };
                    lines.lock().unwrap().push(first.to_string());
                    let path = first.split(' ').nth(1).unwrap_or("/");
                    let path = path.split('?').next().unwrap_or("/");
                    let (kind, body) = match path {
                        "/page" => (
                            "text/html",
                            "<title>sw page</title><script>\
                             setInterval(()=>fetch('/poll?'+Date.now()).catch(()=>0),200);\
                             setInterval(()=>{try{new WebSocket('ws://'+location.host+'/ws')}\
                             catch(e){}},500);\
                             new Worker('/worker.js');\
                             try{new SharedWorker('/shared.js')}catch(e){}\
                             navigator.serviceWorker.register('/sw.js').then(r=>\
                             setInterval(()=>r.update().catch(()=>0),500)).catch(()=>0);\
                             </script>",
                        ),
                        "/worker.js" => (
                            "application/javascript",
                            "setInterval(()=>fetch('/w-poll?'+Date.now()).catch(()=>0),200);",
                        ),
                        "/shared.js" => (
                            "application/javascript",
                            "setInterval(()=>fetch('/s-poll?'+Date.now()).catch(()=>0),200);",
                        ),
                        "/sw.js" => (
                            "application/javascript",
                            "self.addEventListener('install',e=>self.skipWaiting());\
                             self.addEventListener('activate',e=>e.waitUntil(clients.claim()));\
                             self.addEventListener('fetch',e=>e.respondWith(fetch(e.request)));\
                             setInterval(()=>fetch('/sw-poll?'+Date.now()).catch(()=>0),200);",
                        ),
                        _ => ("text/plain", ""),
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        SwOrigin {
            port,
            accepted,
            log,
        }
    }

    fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// A script that reports `typeof WebTransport` and `typeof RTCPeerConnection` to the origin
/// (`/typeof-<from>?wt=…&pc=…`) and opens a WebTransport session to the other port.
fn wt_script(from: &str, other: u16) -> String {
    format!(
        "fetch('/typeof-{from}?wt='+typeof WebTransport+'&pc='+\
         (typeof RTCPeerConnection));\
         try{{new WebTransport('https://127.0.0.1:{other}/wt-{from}')}}catch(e){{}}"
    )
}

/// The page of the vectors a reviewer probed, each at the other port.
fn vectors(other: u16) -> String {
    let out = format!("http://127.0.0.1:{other}");
    format!(
        "<title>vectors</title>\
         <style>@font-face{{font-family:f;src:url({out}/font.woff)}}body{{font-family:f}}</style>\
         <img src='{out}/csp-img.png'>\
         <object data='{out}/object'></object><embed src='{out}/embed'>\
         <audio src='{out}/audio.mp3' autoplay></audio>\
         <video src=/to-outside.mp4 autoplay muted></video>\
         <video src=/hls.m3u8 autoplay muted></video><video src=/media.m3u8 autoplay muted></video>\
         <a id=ping href=/self ping='{out}/ping'>p</a>\
         <script>\
         let x=new XMLHttpRequest();x.open('GET','{out}/xhr');x.send();\
         try{{new EventSource('{out}/es')}}catch(e){{}}\
         try{{navigator.sendBeacon('{out}/beacon','x')}}catch(e){{}}\
         new Worker('/v-worker.js');\
         try{{new SharedWorker('/v-shared.js')}}catch(e){{}}\
         try{{navigator.serviceWorker.register('/sw.js');\
         navigator.serviceWorker.ready.then(()=>setTimeout(()=>fetch('/controlled')\
         .catch(()=>0),500))}}catch(e){{}}\
         let s=document.createElement('script');s.src='{out}/script.js';document.body.append(s);\
         setTimeout(()=>document.getElementById('ping').click(),1500);\
         </script>"
    )
}

/// A UDP socket on 127.0.0.1 at `port`, counting the datagrams it gets.
struct Udp {
    count: Arc<AtomicUsize>,
}

impl Udp {
    fn bind(port: u16) -> Self {
        let socket = std::net::UdpSocket::bind(("127.0.0.1", port)).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while socket.recv(&mut buf).is_ok() {
                seen.fetch_add(1, Ordering::SeqCst);
            }
        });
        Udp { count }
    }

    fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }
}

/// A held view's rule list (16 §6.1): everything blocked, then the tunnel's origin and its
/// WebSocket — anchored at the port's `/`, so a longer port or a user part after it is not
/// let through — `data:` and `blob:`; none for an origin that is not a tunnel's.
#[test]
fn a_held_views_rule_list_lets_through_only_its_origin() {
    let (id, json) = held_rules("http://127.0.0.1:49999").unwrap();
    assert_eq!(id, "sopen-held-http-49999");
    let rules: serde_json::Value = serde_json::from_str(&json).unwrap();
    let rules: Vec<(String, String)> = rules
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["trigger"]["url-filter"].as_str().unwrap().to_string(),
                r["action"]["type"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let rules: Vec<(&str, &str)> = rules
        .iter()
        .map(|(f, a)| (f.as_str(), a.as_str()))
        .collect();
    assert_eq!(
        rules,
        [
            (".*", "block"),
            ("^http://127\\.0\\.0\\.1:49999/", "ignore-previous-rules"),
            ("^ws://127\\.0\\.0\\.1:49999/", "ignore-previous-rules"),
            ("^data:", "ignore-previous-rules"),
            ("^blob:", "ignore-previous-rules"),
        ]
    );
    let (_, tls) = held_rules("https://127.0.0.1:50000").unwrap();
    assert!(
        tls.contains("^https://127\\\\.0") && tls.contains("^wss://"),
        "{tls}"
    );
    for not_a_tunnel in [
        "http://localhost:49999",
        "http://127.0.0.2:49999",
        "http://127.0.0.1:80",
        "http://127.0.0.1",
        "ftp://127.0.0.1:49999",
    ] {
        assert_eq!(held_rules(not_a_tunnel), None, "{not_a_tunnel}");
    }
    // A held view keeps to its origin in every frame; a subframe may show data:, blob:, about:.
    let held = Scope::Held(origin("http://127.0.0.1:49999/app"));
    assert!(held.keeps("http://127.0.0.1:49999/x?y", true));
    assert!(held.keeps("http://127.0.0.1:49999/f", false));
    for out in [
        "http://127.0.0.1:4999/",
        "http://127.0.0.1:499990/",
        "http://127.0.0.1:49998/",
        "http://localhost:49999/",
        "https://127.0.0.1:49999/",
        "http://127.0.0.1:49999@example.com/",
    ] {
        assert!(!held.keeps(out, true), "{out}");
        assert!(
            !held.keeps(out, false),
            "{out}: a subframe goes by the list"
        );
    }
    assert!(!held.keeps("data:text/html,x", true));
    assert!(held.keeps("data:text/html,x", false));
    assert!(held.keeps("about:blank", false));
}

// ---------------------------------------------------------------------------------------------
// Without a window.

/// F-mac-close-race: a process that is not one of WebKit's helpers — a number WebKit gave whose
/// process has gone, another's since — is never killed, and counts as gone.
#[test]
fn a_process_that_is_not_webkits_is_never_ended() {
    let mut sleep = std::process::Command::new("/bin/sleep")
        .arg("600")
        .spawn()
        .unwrap();
    let pid = i32::try_from(sleep.id()).unwrap();
    let mut ending = Ending::default();
    ending.end(vec![pid]);
    std::thread::sleep(Duration::from_millis(200));
    let lives = sleep.try_wait().unwrap().is_none();
    let waited_for = ending.pids.contains(&pid);
    ending.pids.push(pid);
    let there = ending.is_there();
    let _ = sleep.kill();
    let _ = sleep.wait();
    assert!(lives, "the test's own `sleep` was ended");
    assert!(!waited_for, "its end is not waited for");
    assert!(!there, "one of WebKit's that had the number has gone");
    // The names, as WebKit.framework's XPC services have them.
    for helper in [
        "Networking",
        "GPU",
        "WebContent",
        "WebContent.CaptivePortal",
    ] {
        assert!(is_helper(&format!("com.apple.WebKit.{helper}")), "{helper}");
    }
    for other in ["sleep", "com.apple.WebKit", "com.apple.WebKit.WebContentX"] {
        assert!(!is_helper(other), "{other}");
    }
}

/// F-mac-close-race: what cannot be told costs the whole wait and no more: every process that is
/// known gone, the page counts as gone then.
#[test]
fn what_cannot_be_told_costs_the_wait_and_no_more() {
    // No main thread here: WebKit is not asked for its list.
    LIST.with(|l| l.set(List::None));
    ENDING.with(|e| {
        *e.borrow_mut() = Some(Ending {
            unknown: true,
            ..Ending::default()
        })
    });
    let wait = Duration::from_millis(100);
    let start = Instant::now();
    assert!(held_gone(wait, false), "gone after the wait");
    assert!(start.elapsed() >= wait, "{:?}", start.elapsed());
    assert!(ENDING.with(|e| e.borrow().is_none()), "nothing is left");
}

/// The engine is made on the main thread only: anywhere else `Web::new` gets the reason.
#[test]
fn the_engine_is_not_made_off_the_main_thread() {
    let why = engine().err().expect("not on a test's thread");
    assert!(why.contains("main thread"), "{why}");
}

/// §3.3's list: every URL blocked, then the scheme, `data:` and `blob:` let through — in that
/// order, and nothing else.
#[test]
fn the_rule_list_lets_through_only_the_scheme_data_and_blob() {
    let rules: serde_json::Value = serde_json::from_str(RULES).unwrap();
    let rules: Vec<(String, String)> = rules
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["trigger"]["url-filter"].as_str().unwrap().to_string(),
                r["action"]["type"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let rules: Vec<(&str, &str)> = rules
        .iter()
        .map(|(f, a)| (f.as_str(), a.as_str()))
        .collect();
    assert_eq!(
        rules,
        [
            (".*", "block"),
            ("^sopen-page:", "ignore-previous-rules"),
            ("^data:", "ignore-previous-rules"),
            ("^blob:", "ignore-previous-rules"),
        ]
    );
    assert_eq!(crate::scheme::SCHEME, "sopen-page");
}

/// The rule-list folder is made new, never taken over: its own name (the pid and a random
/// suffix), mode 0700, a real folder of this user's; something already at a name — a folder,
/// a link to one — is refused, and what the link points at is untouched.
#[test]
fn the_rule_folder_is_new_private_and_a_real_folder() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let temp = tempfile::tempdir().unwrap();
    let a = make_rules_dir(temp.path()).unwrap();
    let b = make_rules_dir(temp.path()).unwrap();
    assert_ne!(a, b, "each its own");
    let name = a.file_name().unwrap().to_str().unwrap();
    let mine = format!("{RULES_PREFIX}{}-", std::process::id());
    assert!(name.starts_with(&mine), "{name}");
    let meta = std::fs::symlink_metadata(&a).unwrap();
    assert!(meta.file_type().is_dir());
    assert_eq!(meta.permissions().mode() & 0o777, 0o700);
    // SAFETY: reads this process's uid.
    assert_eq!(meta.uid(), unsafe { libc::getuid() });
    let elsewhere = temp.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("kept"), b"x").unwrap();
    let link = temp.path().join("link");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    assert!(make_dir_at(&link).is_err(), "a link at the name");
    assert!(make_dir_at(&elsewhere).is_err(), "a folder at the name");
    assert!(elsewhere.join("kept").exists());
}

/// The sweep removes a dead process's rule-list folder, and nothing else: not a live process's
/// (this one's), not a name without a pid, not another name, and never a link or a file under a
/// dead process's name — a link is not followed, what it points at is untouched.
#[test]
fn a_dead_processs_rule_folder_is_swept_and_nothing_else() {
    let temp = tempfile::tempdir().unwrap();
    let dead = dead_pid();
    let gone = temp.path().join(format!("{RULES_PREFIX}{dead}-00ff"));
    let mine = make_rules_dir(temp.path()).unwrap();
    let other = temp.path().join(format!("{RULES_PREFIX}notapid"));
    let unrelated = temp.path().join("sopen-something-else");
    for dir in [&gone, &other, &unrelated] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for dir in [&gone, &mine, &other, &unrelated] {
        std::fs::write(dir.join("ContentRuleList-x"), b"x").unwrap();
    }
    let target = temp.path().join("target");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("kept"), b"x").unwrap();
    let link = temp.path().join(format!("{RULES_PREFIX}{dead}-link"));
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let file = temp.path().join(format!("{RULES_PREFIX}{dead}-file"));
    std::fs::write(&file, b"x").unwrap();
    sweep(temp.path());
    assert!(!gone.exists(), "a dead process's folder is swept");
    assert!(mine.exists() && other.exists() && unrelated.exists());
    assert!(std::fs::symlink_metadata(&link).is_ok(), "a link stays");
    assert!(target.join("kept").exists(), "its target is untouched");
    assert!(file.exists(), "a file stays");
}

/// A snapshot's bitmap is bounded before it is made: finite positive sizes and scale, at most
/// 64 MiB of RGBA; a normal page at 2× and 3× is its size times the scale.
#[test]
fn a_snapshots_bitmap_is_bounded_before_it_is_made() {
    assert_eq!(bitmap_size(200.0, 120.0, 2.0), Some((400, 240)));
    assert_eq!(bitmap_size(200.0, 120.0, 3.0), Some((600, 360)));
    assert_eq!(
        bitmap_size(2048.0, 2048.0, 2.0),
        Some((4096, 4096)),
        "64 MiB"
    );
    // Over the cap, drawn smaller to fit it (the compose scales it to its frame): a 6K
    // display's window at 2×, absurd sizes.
    for (w, h, scale) in [
        (3008.0, 1692.0, 2.0),
        (2049.0, 2048.0, 2.0),
        (1e9, 1e9, 2.0),
    ] {
        let (pw, ph) = bitmap_size(w, h, scale).expect("drawn smaller");
        assert!(pw * ph * 4 <= MAX_BITMAP, "{w}x{h} at {scale}: {pw}x{ph}");
        let (aspect, drawn) = (w / h, pw as f64 / ph as f64);
        assert!((aspect - drawn).abs() / aspect < 0.01, "{w}x{h}: {pw}x{ph}");
        assert!(
            pw * ph * 4 > MAX_BITMAP / 2,
            "not smaller than it needs: {pw}x{ph}"
        );
    }
    let bad = [
        (f64::NAN, 1.0, 2.0),
        (1.0, f64::INFINITY, 2.0),
        (f64::NEG_INFINITY, 1.0, 2.0),
        (1.0, 1.0, f64::NAN),
        (1.0, 1.0, f64::INFINITY),
        (-1.0, 1.0, 2.0),
        (0.0, 1.0, 2.0),
        (1.0, 1.0, 0.0),
        (1.0, 1.0, -2.0),
        (f64::MAX, f64::MAX, 2.0),
        (1e9, 1e-9, 2.0),
    ];
    for (w, h, scale) in bad {
        assert_eq!(bitmap_size(w, h, scale), None, "{w}x{h} at {scale}");
    }
}

/// sopen's Objective-C classes carry its prefix, so no class of another loaded framework can
/// take their names.
#[test]
fn the_objc_classes_are_sopens_own() {
    let names = [
        PageView::class().name(),
        Scheme::class().name(),
        Navigation::class().name(),
        Shield::class().name(),
        HostView::class().name(),
    ];
    let names: Vec<_> = names.iter().map(|n| n.to_string_lossy()).collect();
    assert_eq!(
        names,
        [
            "SopenPageView",
            "SopenScheme",
            "SopenNavigation",
            "SopenShield",
            "SopenTestHostView"
        ]
    );
}

/// The context-menu identifiers dropped are WebKit's own strings (its `_WKMenuItemIdentifier…`
/// constants, read from the WebKit this process links).
#[test]
fn the_dropped_menu_items_are_webkits_own_identifiers() {
    for name in DROPPED_MENU_ITEMS {
        let symbol = std::ffi::CString::new(format!("_{name}")).unwrap();
        // SAFETY: a lookup in the loaded images; a hit is an `NSString *const`.
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, symbol.as_ptr()) };
        assert!(!found.is_null(), "WebKit has no {symbol:?}");
        // SAFETY: as above.
        let value = unsafe { &**found.cast::<*const NSString>() }.to_string();
        assert_eq!(value, name);
    }
}

/// The monitor reads the keys [`route`] tells apart: Esc and the F-keys by their key codes, W
/// and Q by their characters, the digit row; ⌘ as egui-winit reports it.
#[test]
fn the_monitor_reads_keys_as_the_route_does() {
    use egui::Key::*;
    let codes = [
        (53, Escape),
        (122, F1),
        (120, F2),
        (99, F3),
        (118, F4),
        (96, F5),
        (97, F6),
        (98, F7),
        (100, F8),
        (101, F9),
        (109, F10),
        (103, F11),
        (111, F12),
        (18, Num1),
        (29, Num0),
    ];
    for (code, key) in codes {
        assert_eq!(key_of(code, ""), Some(key), "{code}");
    }
    assert_eq!(key_of(13, "w"), Some(W));
    assert_eq!(
        key_of(6, "W"),
        Some(W),
        "by the character, wherever the layout puts it"
    );
    assert_eq!(key_of(12, "q"), Some(Q));
    assert_eq!(key_of(0, "a"), None);
    assert_eq!(
        key_of(13, "ц"),
        Some(W),
        "a Russian layout's W key, by its code"
    );
    assert_eq!(key_of(12, "й"), Some(Q));
    assert_eq!(key_of(13, "ς"), Some(W), "a Greek layout's");
    assert_eq!(key_of(13, ""), Some(W), "no characters");
    assert_eq!(key_of(0, "q"), Some(Q), "AZERTY's Q, by its character");
    assert_eq!(key_of(12, "a"), None, "AZERTY's A is not Q");
    let cmd = modifiers_of(NSEventModifierFlags::Command);
    assert!(cmd.mac_cmd && cmd.command && !cmd.ctrl);
    assert_eq!(route(Keyboard::Page, W, cmd), Route::TakeBackAndAct);
    let ctrl = modifiers_of(NSEventModifierFlags::Control);
    assert_eq!(
        route(Keyboard::Page, W, ctrl),
        Route::Page,
        "a Mac's ⌃W is the page's"
    );
}

/// An address window keeps to its origin — scheme, host and port, a default port spelled or not,
/// no user info counted; a file view keeps to its own scheme host, and its subframes may show
/// `data:`, `blob:` and `about:`.
#[test]
fn a_view_keeps_to_its_scope() {
    let address = Scope::Address(origin("http://127.0.0.1:8080/app/"));
    assert!(address.keeps("http://127.0.0.1:8080/other?q#f", true));
    assert!(address.keeps("HTTP://user:pw@127.0.0.1:8080/", true));
    assert!(!address.keeps("http://127.0.0.1:8081/", true));
    assert!(!address.keeps("https://127.0.0.1:8080/", true));
    assert!(!address.keeps("http://localhost:8080/", true));
    assert!(
        address.keeps("https://elsewhere.example/", false),
        "subframes load"
    );
    let default = Scope::Address(origin("https://example.test/"));
    assert!(default.keeps("https://example.test:443/x", true));
    assert!(!default.keeps("https://example.test.evil/", true));
    let v6 = origin("http://[::1]:9000/").unwrap();
    assert_eq!((v6.host.as_str(), v6.port), ("[::1]", Some(9000)));
    let host = Host::new();
    let page = Scope::Page(host.clone());
    assert!(page.keeps(&host.url("sub/a b.html"), true));
    assert!(
        !page.keeps(&Host::new().url("a.html"), true),
        "another view's"
    );
    assert!(!page.keeps("https://example.test/", true));
    assert!(
        !page.keeps("data:text/html,x", true),
        "a link to data: is not followed"
    );
    assert!(page.keeps("data:text/html,x", false));
    assert!(page.keeps("about:srcdoc", false));
    assert!(!page.keeps("https://example.test/", false));
    assert_eq!(page.document(&host.url("sub/a b.html")), "sub/a b.html");
    assert_eq!(page.document(&host.url("%E2%82%AC.html")), "%E2%82%AC.html");
    assert_eq!(decoded("%E2%82%AC.html"), "€.html");
}

/// A stuck child ends: by its own watchdog (exit 124, said on stderr), and — should that not
/// come — killed by the parent at its deadline.
#[test]
fn a_stuck_child_ends() {
    let temp = tempfile::tempdir().unwrap();
    let own = child("hang", temp.path(), &[(CHILD_WATCHDOG, "300")], DEADLINE);
    assert!(!own.killed, "{}", own.stderr);
    assert_eq!(own.status.code(), Some(124), "{}", own.stderr);
    assert!(own.stderr.contains("did not end within"), "{}", own.stderr);
    assert!(
        own.stdout.contains("before the hang"),
        "a byte not UTF-8 keeps the rest: {:?}",
        own.stdout
    );
    let deadline = Duration::from_millis(500);
    let parent = child("hang", temp.path(), &[], deadline);
    assert!(parent.killed, "{:?}", parent.status);
    assert!(
        parent.took < deadline + Duration::from_secs(5),
        "{:?}",
        parent.took
    );
}
