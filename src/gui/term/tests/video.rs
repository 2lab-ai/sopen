//! X7-video (10 §8 "Video", T8, T22): a video's view in the terminal — its screen in cells, the
//! frame on screen a `Video` region carrying its pixels, drawn as a picture is (kitty's here,
//! through the backend's bytes in the strict [`Vt`]); playback on a local screen, the first frame
//! and `F12 plays it in the window` on a remote one, with no player and no audio output; the
//! decode at the region's pixels; the window's own screen as before. The media window is the
//! media module's as `open` makes it ([`TestWindow`]), its sound to a stand-in output.

use super::*;
use crate::config::Screen;
use crate::gui::media::fixtures;
use crate::gui::media::{TestWindow, CROP_AND_CUT_IN_THE_WINDOW, PLAYS_IN_THE_WINDOW};
use crate::gui::playback::{Recorder, Sink};
use crate::gui::term::screen::{InForce, Source};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The fixtures' frame rate.
const FPS: f64 = 30.0;

/// A video whose frames carry their index as their colour: 2 s of `w` × `h` at 30 fps, every
/// pixel of frame `n` grey `4n` — FFV1 in Matroska, lossless, so the grey read back is the index
/// ([`index_of`]); `sound`: a silent track besides. `None` (the test skips) without ffmpeg.
fn indexed(dir: &Path, (w, h): (u32, u32), sound: bool) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join(format!("clip-{w}x{h}.mkv"));
    let picture =
        format!("color=black:s={w}x{h}:r=30:d=2,format=rgb24,geq=r='4*N':g='4*N':b='4*N'");
    let mut args = vec!["-f", "lavfi", "-i", &picture];
    if sound {
        args.extend(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
        args.extend(["-t", "2", "-c:a", "pcm_s16le"]);
    }
    args.extend(["-c:v", "ffv1", "-pix_fmt", "bgr0"]);
    fixtures::make(&tools, &args, &path);
    Some(path)
}

/// The index an [`indexed`] frame's pixel carries.
fn index_of(rgba: &[u8]) -> i64 {
    (f64::from(rgba[0]) / 4.0).round() as i64
}

/// A backend on a scripted `cols` × `rows` terminal that answers kitty's graphics query `OK`, its
/// cell 8 × 16, entered, with `screen` in force (`SOPEN_SCREEN`'s; none: as a test's backend,
/// which reads no process).
fn video_backend(
    cols: u16,
    rows: u16,
    screen: Option<Screen>,
) -> (Backend<Tape, Bytes>, Tape, Bytes) {
    let tape = Tape::default();
    {
        let mut s = tape.0.borrow_mut();
        s.size = (cols, rows);
        s.graphics = true;
        s.cell = Some((8, 16));
    }
    let bytes = Bytes::default();
    let mut b = Backend::new(tape.clone(), bytes.clone(), skin(), true);
    b.screen_in_force = screen.map(|screen| InForce {
        screen,
        source: Source::Variable,
    });
    b.enter().unwrap();
    (b, tape, bytes)
}

/// `win`'s passes in `b`, `events` with the first, each printed, until `done` — at most
/// [`HANG`], a ceiling for a hang only; `gap` between two.
fn passes(
    b: &mut Backend<Tape, Bytes>,
    win: &mut TestWindow,
    mut events: Vec<egui::Event>,
    gap: Duration,
    mut done: impl FnMut(&Backend<Tape, Bytes>, &TestWindow) -> bool,
) {
    let at = Instant::now();
    loop {
        b.pass(win, std::mem::take(&mut events)).unwrap();
        b.draw().unwrap();
        if done(b, win) {
            return;
        }
        assert!(at.elapsed() < HANG, "not done within {HANG:?}");
        std::thread::sleep(gap);
    }
}

/// The key `code`, pressed, as the translator gives it to egui.
fn pressed(b: &mut Backend<Tape, Bytes>, code: KeyCode) -> Vec<egui::Event> {
    b.take(&plain(code)).0
}

/// The video region of `b`'s last pass with its pixels: its cells (on its grid) and its frame.
fn video_region(b: &Backend<Tape, Bytes>) -> Option<(Cells, cells::Picture)> {
    let regions = cells::regions(&b.ctx);
    let mut videos = regions.iter().filter(|r| r.kind == Kind::Video);
    let r = videos.next()?;
    assert!(videos.next().is_none(), "one video region");
    Some((r.cells, r.picture.clone().expect("the frame's pixels")))
}

/// Kitty's images alive after `chunk` (the bytes of one frame), from those alive before: a
/// transmit's id added, a delete of an image (`d=I`) taking its id, `d=A` all.
fn alive_after(alive: &mut BTreeSet<String>, chunk: &str) {
    for command in chunk.split("\x1b_G").skip(1) {
        let keys = command.split([';', '\x1b']).next().unwrap_or("");
        let get = |k: &str| {
            (keys.split(','))
                .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
                .map(str::to_string)
        };
        match (get("a").as_deref(), get("d").as_deref()) {
            (Some("t"), _) => {
                alive.insert(get("i").unwrap());
            }
            (Some("d"), Some("I")) => {
                alive.remove(&get("i").unwrap());
            }
            (Some("d"), Some("A")) => alive.clear(),
            _ => {}
        }
    }
}

/// The row of `vt` that holds `text`.
fn row_with(vt: &Vt, rows: u16, text: &str) -> u16 {
    (0..rows)
        .find(|&y| vt.row(y).contains(text))
        .unwrap_or_else(|| panic!("no row holds {text:?}:\n{}", vt.text()))
}

/// X7-video (10 §8 "Video"): a video's view in the terminal is cells — the frame titled
/// `Video Edit` (row 0), black inside, under it the transport row (`Play`, the clock line), the
/// row `crop and cut: F12 in the window`, the status row (what the file is, no screen named on a
/// local one) and the F-key row — and one `Video` region with the frame's pixels at the whole
/// inside, drawn by kitty there (sent, placed over all of it); no hand-off box anywhere.
#[test]
fn x7_video_the_views_cells_and_its_frame_a_region_of_its_pixels() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, bytes) = video_backend(60, 20, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let (cells_at, frame) = video_region(&b).unwrap();
    assert_eq!(
        cells_at,
        Cells::new(1, 1, 58, 14),
        "the whole inside of the frame"
    );
    let ((t, _), rgba) = win.shown().unwrap();
    assert_eq!(t, 0.0);
    assert_eq!(frame.pixels.dimensions(), win.decode().unwrap());
    assert_eq!(
        frame.pixels.as_raw().as_slice(),
        rgba,
        "the frame on screen's pixels"
    );
    let vt = bytes.vt(60, 20);
    let screen = vt.text();
    assert!(vt.row(0).contains("Video Edit"), "{screen}");
    let transport = vt.row(16);
    assert!(
        transport.contains("Play") && transport.contains("0:00.00 / 0:02.00"),
        "the transport row:\n{screen}"
    );
    assert_eq!(vt.row(17).trim(), CROP_AND_CUT_IN_THE_WINDOW, "{screen}");
    let status = vt.row(18);
    assert!(
        status.contains("160×90 · 30.00 fps · 0:02.00 · no audio"),
        "{screen}"
    );
    assert!(
        !status.contains("screen:"),
        "a local screen is not named:\n{screen}"
    );
    assert!(vt.row(19).contains("Help"), "the F-key row last:\n{screen}");
    assert_eq!(b.screen().hand_offs, [], "no hand-off box:\n{screen}");
    let place = vt
        .graphics
        .iter()
        .find(|g| g.action() == "p")
        .expect("placed");
    assert_eq!(place.at, (1, 1));
    assert_eq!((place.get("c"), place.get("r")), (Some("58"), Some("14")));
}

/// A dialog over the frame (F1's help, cells on a layer above): its cells win and the frame's
/// region is off — its kitty placement deleted before the help's cells — and Esc brings it back.
/// The help's Space line says both its meanings — one text in both backends (T27): the window's
/// help has the same line.
#[test]
fn x7_video_a_dialog_over_the_frame_takes_it_off_and_the_help_says_space() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, bytes) = video_backend(100, 40, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let from = bytes.0.borrow().len();
    let f1 = pressed(&mut b, KeyCode::F(1));
    passes(&mut b, &mut win, f1, Duration::from_millis(5), |b, _| {
        crate::gui::help::is_open(&b.ctx)
    });
    let shown = b.screen().pictures;
    assert!(
        shown.len() == 1 && !shown[0].whole,
        "the region off under the help: {shown:?}"
    );
    let text = bytes.text();
    assert!(
        text[from..].contains("a=d,d=i,"),
        "its placement deleted: {:?}",
        &text[from..]
    );
    let vt = bytes.vt(100, 40);
    let screen = vt.text();
    let space = row_with(&vt, 40, "Play, pause (in a terminal on a remote screen:");
    assert!(
        vt.row(space + 1).contains("F12 plays it in the window)"),
        "Space's two meanings in the help:\n{screen}"
    );
    let (window, _) = (Window::key_lines(&win).into_iter())
        .find(|(k, _)| k == "Space")
        .map(|(_, line)| (line, ()))
        .unwrap();
    assert_eq!(
        window,
        "Play, pause (in a terminal on a remote screen: F12 plays it in the window)"
    );
    let esc = pressed(&mut b, KeyCode::Esc);
    passes(&mut b, &mut win, esc, Duration::from_millis(5), |b, _| {
        !crate::gui::help::is_open(&b.ctx)
    });
    let shown = b.screen().pictures;
    assert!(shown.len() == 1 && shown[0].whole, "back: {shown:?}");
}

/// Full screen (`F`, 08 §4a), as the image's: the frame's region the whole terminal but its status
/// row — no frame, transport, crop or F-key row — and `F` or Esc gives them back.
#[test]
fn x7_video_full_screen_is_the_region_over_all_but_the_status_row() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, bytes) = video_backend(60, 20, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    for back in [KeyCode::Char('f'), KeyCode::Esc] {
        let f = pressed(&mut b, KeyCode::Char('f'));
        passes(&mut b, &mut win, f, Duration::from_millis(5), |b, _| {
            video_region(b).is_some_and(|(at, _)| at == Cells::new(0, 0, 60, 19))
        });
        assert!(Window::full_screen(&win));
        let vt = bytes.vt(60, 20);
        assert!(
            vt.row(19).contains("160×90"),
            "its status row:\n{}",
            vt.text()
        );
        assert!(
            !vt.text().contains("Video Edit"),
            "no frame:\n{}",
            vt.text()
        );
        let key = pressed(&mut b, back);
        passes(&mut b, &mut win, key, Duration::from_millis(5), |b, _| {
            video_region(b).is_some_and(|(at, _)| at == Cells::new(1, 1, 58, 14))
        });
    }
}

/// X7-video on a local screen (T8): Space plays — through the null output, the clock the wall's —
/// and each frame put up is the region's, under a key of its own, its pixels the decoded frame of
/// its time (its index is its grey), 15 of them; kitty keeps one image alive after every frame
/// printed.
#[test]
fn x7_video_plays_on_a_local_screen_each_frame_a_new_key_of_its_own_pixels() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, bytes) = video_backend(60, 20, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let mut alive = BTreeSet::new();
    alive_after(&mut alive, &bytes.text());
    let space = pressed(&mut b, KeyCode::Char(' '));
    let mut keys = BTreeSet::new();
    let mut seen = bytes.0.borrow().len();
    passes(&mut b, &mut win, space, Duration::from_millis(5), |b, w| {
        let text = bytes.text();
        alive_after(&mut alive, &text[seen..]);
        seen = text.len();
        assert!(alive.len() <= 1, "one image alive: {alive:?}");
        if let (Some(((pts, None), rgba)), Some((_, frame))) = (w.shown(), video_region(b)) {
            assert_eq!(frame.pixels.as_raw().as_slice(), rgba);
            assert_eq!(
                index_of(rgba),
                (pts * FPS).round() as i64,
                "the frame of {pts}"
            );
            keys.insert(frame.key);
        }
        keys.len() >= 15
    });
    assert!(win.plays() >= 1 && win.player().is_some(), "playing");
}

/// 8 s of `testsrc2` at 160 × 90, 30 fps, H.264, no sound: a playback of a test never reaches
/// its end (nor loops) while it is measured, on a slow runner too.
fn steady_clip(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("steady.mp4");
    let args = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=160x90:rate=30:duration=8",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
    ];
    fixtures::make(&tools, &args, &path);
    Some(path)
}

/// Frames are dropped, not queued, when passes are slow (T8): with 150 ms between passes (and
/// what a pass itself takes), 12 passes that show a frame of the playback. Queued — one frame
/// shown a pass — the picture moves on one frame (33 ms) a pass, whatever the gap; dropped, a pass
/// moves it on by its gap, up to the decoder's queue (6 frames, 0.2 s at this clip's 30 fps: past it, as built, the
/// picture falls behind the clock by the rest every pass — 10 §8). So: between the last 4 passes
/// (3 moves), each moves the picture on by more than 2.5 frames, and the player counted the frames it skipped.
/// How far behind the clock the frames are is the machine's (a slow runner's passes come 0.25 s
/// apart, where the lag grows) and is printed, not asserted.
#[test]
fn x7_video_slow_passes_drop_frames_not_queue_them() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = steady_clip(tmp.path()) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, _bytes) = video_backend(60, 20, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let space = pressed(&mut b, KeyCode::Char(' '));
    // (Since the last pass, the frame's time, behind) of each pass that showed a frame of the
    // playback.
    let mut seen: Vec<(f64, f64, f64)> = vec![];
    let mut last = Instant::now();
    let mut dropped = 0;
    passes(
        &mut b,
        &mut win,
        space,
        Duration::from_millis(150),
        |_, w| {
            let gap = last.elapsed().as_secs_f64();
            last = Instant::now();
            if let Some(((pts, None), _)) = w.shown() {
                seen.push((gap, pts, w.playhead() - pts));
            }
            dropped = dropped.max(w.player().map_or(0, |(_, d)| d));
            seen.len() >= 12
        },
    );
    let tail = &seen[seen.len() - 4..];
    // What the runs saw (printed with `--nocapture`, kept with a failure's output).
    eprintln!("x7-video slow passes: (gap, pts, behind) of the last 4: {tail:.3?}");
    for step in tail.windows(2) {
        let moved = step[1].1 - step[0].1;
        assert!(
            moved > 2.5 / 30.0,
            "a pass moved the picture on by {moved:.3} s, as a queue's one frame a pass does: \
             {tail:.3?}"
        );
    }
    assert!(dropped > 10, "frames dropped, not queued: {dropped}");
}

/// X7-video on a remote screen (T12, T22): no player starts and no audio output is opened — the
/// first frame shows, and the paused frame after a seek (→: a second on) — and Space says
/// `F12 plays it in the window` on the status row, which carries the screen's line in the text's
/// colour (never the error's); a local screen with the same file plays it, its sound to the
/// output, so the remote one's nothing is the screen's.
#[test]
fn x7_video_a_remote_screen_shows_the_first_frame_and_plays_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), true) else {
        return;
    };
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let (mut b, _tape, bytes) = video_backend(100, 20, Some(Screen::Remote));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let (_, frame) = video_region(&b).unwrap();
    assert_eq!(index_of(frame.pixels.as_raw()), 0, "the first frame");
    // Space: its answer, or a player (the failure, at once).
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(&mut b, &mut win, space, Duration::from_millis(5), |_, w| {
        !w.status().0.is_empty() || w.player().is_some()
    });
    // A while for a playback that would have started to show itself.
    let till = Instant::now() + Duration::from_millis(500);
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(20),
        |_, _| Instant::now() > till,
    );
    assert_eq!(win.status(), (PLAYS_IN_THE_WINDOW.to_string(), false));
    assert_eq!((win.plays(), win.player()), (0, None), "no player started");
    assert_eq!(
        output.opens.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "no audio output"
    );
    let vt = bytes.vt(100, 20);
    let y = row_with(&vt, 20, "screen: remote (SOPEN_SCREEN)");
    let status = vt.row(y);
    assert!(
        status
            .trim_start()
            .starts_with("screen: remote (SOPEN_SCREEN) · F12 plays it in the window · 160×90"),
        "the status row: {status:?}"
    );
    let x = status.find("screen:").unwrap() as u16;
    assert_eq!(
        vt.cell(x, y).fg,
        Ink::Rgb(chrome::PALETTE.text),
        "the screen's line in the text's colour"
    );
    // A seek: the paused frame there.
    let right = pressed(&mut b, KeyCode::Right);
    passes(&mut b, &mut win, right, Duration::from_millis(5), |b, w| {
        w.frame_ready() && video_region(b).is_some_and(|(_, f)| index_of(f.pixels.as_raw()) == 30)
    });
    assert_eq!(win.plays(), 0);
    // The same file on a local screen plays, its sound to the output.
    let mut local = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let (mut b, _tape, bytes) = video_backend(100, 20, Some(Screen::Local));
    passes(
        &mut b,
        &mut local,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(
        &mut b,
        &mut local,
        space,
        Duration::from_millis(5),
        |_, w| w.player().is_some(),
    );
    assert_eq!(output.opens.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(!bytes.vt(100, 20).text().contains("screen:"));
}

/// The transport row's `Play` label (X7-video): a click on it is Space — a player on a local
/// screen, the F12 line and no player on a remote one — and on a playing one it reads `Pause`,
/// whose click pauses.
#[test]
fn x7_video_a_click_on_play_is_space() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    for screen in [Screen::Local, Screen::Remote] {
        let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
        let (mut b, _tape, bytes) = video_backend(60, 20, Some(screen));
        passes(
            &mut b,
            &mut win,
            vec![],
            Duration::from_millis(5),
            |b, w| w.frame_ready() && video_region(b).is_some(),
        );
        let row = row_with(&bytes.vt(60, 20), 20, "0:00.00 / 0:02.00");
        assert!(bytes.vt(60, 20).row(row).contains(" Play "));
        let click = |b: &mut Backend<Tape, Bytes>| -> Vec<egui::Event> {
            super::click(3, row)
                .iter()
                .flat_map(|ev| b.take(ev).0)
                .collect()
        };
        let events = click(&mut b);
        passes(
            &mut b,
            &mut win,
            events,
            Duration::from_millis(5),
            |_, w| w.player().is_some() || !w.status().0.is_empty(),
        );
        match screen {
            Screen::Local => {
                assert_eq!(win.plays(), 1, "a click played it");
                passes(
                    &mut b,
                    &mut win,
                    vec![],
                    Duration::from_millis(5),
                    |b, _| {
                        let vt = bytes.vt(60, 20);
                        let _ = b;
                        vt.row(row).contains(" Pause ")
                    },
                );
                let events = click(&mut b);
                passes(
                    &mut b,
                    &mut win,
                    events,
                    Duration::from_millis(5),
                    |_, w| w.player().is_none(),
                );
            }
            Screen::Remote => {
                assert_eq!(win.status(), (PLAYS_IN_THE_WINDOW.to_string(), false));
                assert_eq!((win.plays(), win.player()), (0, None));
            }
        }
    }
}

/// 12 s of `testsrc2` at 1280 × 720, 30 fps, H.264, with a silent AAC track: long enough that no
/// playback of a test reaches its end, on a slow runner too.
fn long_clip(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("long.mp4");
    let args = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=1280x720:rate=30:duration=12",
        "-f",
        "lavfi",
        "-i",
        "anullsrc=r=48000:cl=stereo",
        "-t",
        "12",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
    ];
    fixtures::make(&tools, &args, &path);
    Some(path)
}

/// F12 from a terminal back to the window (10 §7.2: the same media window, now in a window's
/// context): the size the terminal decoded at (320 × 180 for 1280 × 720 in 40 cells) is the
/// window's own (1280 × 720, its fit) from the window's first passes — never a rest's wait with
/// the terminal's frame stretched over the window. Paused, the frame on screen is decoded again
/// at the window's size. Playing (a second in), the playback goes on with its frames at the
/// window's size — the first of them of the time the switch came at or later, and the frames
/// catching up with the clock (less than 0.3 s behind it within 5 s; the new decoder's start-up
/// time is the machine's) — and its sound
/// untouched: no playback started again, the audio output opened once; and so again on the way
/// back to a terminal, at its size.
#[test]
fn x7_video_back_in_the_window_its_own_decode_size_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = long_clip(tmp.path()) else {
        return;
    };
    let window = (1280, 720);
    for playing in [false, true] {
        let output = Recorder::new();
        let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
        let (mut b, _tape, _bytes) = video_backend(42, 20, Some(Screen::Local));
        passes(
            &mut b,
            &mut win,
            vec![],
            Duration::from_millis(5),
            |b, w| w.frame_ready() && video_region(b).is_some(),
        );
        assert_eq!(win.decode(), Some((320, 180)), "the terminal's");
        if playing {
            // The loop off, so the playback is this one until the clip's end.
            let shift_l = b.take(&key(KeyCode::Char('L'), KeyModifiers::SHIFT)).0;
            let space = pressed(&mut b, KeyCode::Char(' '));
            let keys = shift_l.into_iter().chain(space).collect();
            // A second in, so a picture decoded again from anywhere but the clock shows it.
            passes(
                &mut b,
                &mut win,
                keys,
                Duration::from_millis(5),
                |_, w| matches!(w.shown(), Some(((pts, None), _)) if pts >= 1.0),
            );
            assert_eq!(win.plays(), 1);
        }
        let opens = output.opens.load(std::sync::atomic::Ordering::SeqCst);
        let before = win.playhead();
        // F12: the window's context from here on.
        let mut drv = Driver::new(800.0, 600.0);
        drv.idle(&mut win, 2);
        assert_eq!(
            win.decode(),
            Some(window),
            "playing {playing}: the window's size from its first passes, no rest's wait"
        );
        let frame = (window.0 * window.1 * 4) as usize;
        drv.until(&mut win, 30, |w| {
            w.shown()
                .is_some_and(|((_, key), rgba)| rgba.len() == frame && key.is_none() == playing)
        });
        if playing {
            assert!(win.player().is_some(), "the playback goes on");
            assert_eq!(win.plays(), 1, "not started again");
            assert_eq!(
                output.opens.load(std::sync::atomic::Ordering::SeqCst),
                opens,
                "the audio output not opened again"
            );
            // Its first frame at the window's size is of the time the switch came at or later —
            // the picture decoded again from the clock, never from the playback's start (how long
            // the new decoder takes to start is the machine's: 0.3–0.5 s on CI's runners) — and
            // the frames catch up with the clock: one less than 0.3 s behind it within 5 s.
            let pts = |w: &TestWindow| w.shown().unwrap().0 .0;
            let behind = |w: &TestWindow| w.playhead() - pts(w);
            assert!(
                pts(&win) >= before - 0.05,
                "the window's first frame is of {:.3} s, the switch came at {before:.3} s",
                pts(&win)
            );
            let caught_up = |w: &TestWindow| {
                w.shown()
                    .is_some_and(|((_, key), rgba)| key.is_none() && rgba.len() == frame)
                    && behind(w) < 0.3
            };
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut most = behind(&win);
            while !caught_up(&win) && Instant::now() < deadline {
                drv.idle(&mut win, 1);
                std::thread::sleep(Duration::from_millis(5));
                most = most.max(behind(&win));
            }
            assert!(
                caught_up(&win),
                "the window's frames never caught up with the clock in 5 s: {:.3} s behind \
                 (at most {most:.3})",
                behind(&win)
            );
            // What the runs saw (printed with `--nocapture`, kept with a failure's output).
            eprintln!("x7-video switch to the window: at most {most:.3} s behind");
            let before = win.playhead();
            // F12 again, to a terminal: its own size at once, the sound going on there too.
            let (mut b, _tape, _bytes) = video_backend(42, 20, Some(Screen::Local));
            let small = 320 * 180 * 4;
            passes(
                &mut b,
                &mut win,
                vec![],
                Duration::from_millis(5),
                |_, w| {
                    w.shown()
                        .is_some_and(|((_, key), rgba)| rgba.len() == small && key.is_none())
                },
            );
            assert_eq!(win.decode(), Some((320, 180)));
            assert!(
                pts(&win) >= before - 0.05,
                "the terminal's first frame is of {:.3} s, the switch came at {before:.3} s",
                pts(&win)
            );
            let caught_up = |w: &TestWindow| {
                w.shown()
                    .is_some_and(|((_, key), rgba)| key.is_none() && rgba.len() == small)
                    && behind(w) < 0.3
            };
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut most = behind(&win);
            while !caught_up(&win) && Instant::now() < deadline {
                b.pass(&mut win, vec![]).unwrap();
                b.draw().unwrap();
                std::thread::sleep(Duration::from_millis(5));
                most = most.max(behind(&win));
            }
            assert!(
                caught_up(&win),
                "the terminal's frames never caught up with the clock in 5 s: {:.3} s behind \
                 (at most {most:.3})",
                behind(&win)
            );
            eprintln!("x7-video switch to a terminal: at most {most:.3} s behind");
            assert!(win.player().is_some(), "the playback goes on");
            assert_eq!(win.plays(), 1, "not started again");
            assert_eq!(
                output.opens.load(std::sync::atomic::Ordering::SeqCst),
                opens
            );
        }
    }
}

/// A size the terminal chose that is the window's too — 640 × 360 decoded at its own size in an
/// 80 × 23-cell region and fitted in a window — is the window's from the switch on: its next
/// change (full screen in a smaller window) waits the window's rest, as any, never once more at
/// once as the terminal's.
#[test]
fn x7_video_a_terminal_size_the_window_shares_is_the_windows() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (640, 360), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, _bytes) = video_backend(82, 29, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    assert_eq!(win.decode(), Some((640, 360)), "the terminal's");
    // F12: the window's, the same size.
    let mut drv = Driver::new(400.0, 300.0);
    drv.until(&mut win, 30, |w| w.frame_ready() && w.mapped());
    drv.idle(&mut win, 3);
    assert_eq!(
        win.decode(),
        Some((640, 360)),
        "the window's too: nothing decoded again"
    );
    // Full screen: its own size, once the view has rested.
    let at = Instant::now();
    drv.key(&mut win, Key::F, Modifiers::NONE);
    drv.until(&mut win, 30, |w| w.decode() != Some((640, 360)));
    assert!(
        at.elapsed() >= Duration::from_millis(300),
        "after the window's rest, not at once: {:?}",
        at.elapsed()
    );
}

/// The window — no screen in its context — paints its egui screen as before: no region, the frame
/// drawn by egui (its map), decoded at the window's size, and Space plays there whatever the
/// terminal's screen was.
#[test]
fn x7_video_a_window_paints_its_egui_screen_as_before() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let mut drv = Driver::new(800.0, 600.0);
    drv.until(&mut win, 30, |w| w.frame_ready() && w.mapped());
    assert!(!Window::paints_cells_in(&win, &drv.ctx));
    assert!(cells::regions(&drv.ctx).is_empty(), "no region in a window");
    assert_eq!(win.decode(), Some((160, 90)));
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    drv.until(&mut win, 30, |w| w.player().is_some());
    assert_eq!(win.plays(), 1);
}

/// X7-video: frames are decoded at the region's pixels (its cells × the cell's) in a terminal,
/// even and with the picture's aspect — 320 × 180 for a 1280 × 720 file in a 40-cell region of
/// 8 × 16 cells, never 1280 wide — by the paused frame and the playback alike; a resize decodes
/// again at the new region once it has rested (the media window's 300 ms).
#[test]
fn x7_video_decodes_at_its_regions_pixels_never_the_windows() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (1280, 720), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, _bytes) = video_backend(42, 20, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    assert_eq!(video_region(&b).unwrap().0.width, 40);
    assert_eq!(win.decode(), Some((320, 180)));
    assert_eq!(
        win.shown().unwrap().1.len(),
        320 * 180 * 4,
        "the paused frame's"
    );
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(&mut b, &mut win, space, Duration::from_millis(5), |_, w| {
        matches!(w.shown(), Some(((_, None), _)))
    });
    assert_eq!(
        win.shown().unwrap().1.len(),
        320 * 180 * 4,
        "the playback's"
    );
    let wider = b.take(&CEvent::Resize(82, 30)).0;
    let resized = Instant::now();
    passes(&mut b, &mut win, wider, Duration::from_millis(5), |_, w| {
        w.decode() != Some((320, 180))
    });
    assert!(
        resized.elapsed() >= Duration::from_millis(300),
        "after the rest"
    );
    assert_eq!(
        win.decode(),
        Some((640, 360)),
        "80 × 24 cells: 640 × 384 pixels"
    );
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |_, w| {
            w.shown()
                .is_some_and(|(_, rgba)| rgba.len() == 640 * 360 * 4)
        },
    );
}

/// A tiny terminal (the must-fix bar): the video's view at a few sizes too small for a frame's
/// inside — no panic, no hang, no empty region, the decode at least 2 × 2, the window not failed
/// (its first frame decodes) and its screen settled.
#[test]
fn x7_video_a_tiny_terminal_has_no_region_and_no_panic() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    for (cols, rows) in [(8, 7), (10, 9), (8, 30), (100, 7), (2, 2)] {
        let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
        let (mut b, _tape, _bytes) = video_backend(cols, rows, Some(Screen::Local));
        passes(
            &mut b,
            &mut win,
            vec![],
            Duration::from_millis(5),
            |_, w| Window::ready(w),
        );
        let (w, h) = win.decode().unwrap();
        assert!(w >= 2 && h >= 2, "{cols}×{rows}: {w}×{h}");
        for p in &b.screen().pictures {
            assert!(!p.at.is_empty(), "{cols}×{rows}: an empty region: {p:?}");
        }
        let space = pressed(&mut b, KeyCode::Char(' '));
        passes(&mut b, &mut win, space, Duration::from_millis(5), |_, w| {
            w.player().is_some()
        });
    }
}

/// X7-video in the browser (10 §8): Enter on a video opens its view as cells — the view's frame
/// under the title row, its transport, crop and status rows, the frame a region kitty draws — and
/// no hand-off box; the end deletes its image before the terminal is left. `F` there is full
/// screen as an image's: no row of the browser's or the view's but the view's status row.
#[test]
fn x7_video_a_videos_view_in_the_browser() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("videos");
    std::fs::create_dir_all(&root).unwrap();
    let Some(clip) = indexed(&root, (160, 90), false) else {
        return;
    };
    assert!(clip.exists());
    let fx = kitty::browser_on(tmp, root);
    let (b, _tape, bytes) =
        kitty::picture_run(&fx, vec![plain(KeyCode::Down), plain(KeyCode::Enter)]);
    let text = bytes.text();
    let mut vt = Vt::new(100, 30);
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    let screen = vt.text();
    let frame = row_with(&vt, 30, "Video Edit");
    let transport = row_with(&vt, 30, "0:00.00 / 0:02.00");
    assert!(vt.row(transport).contains("Play"), "{screen}");
    assert_eq!(
        vt.row(transport + 1).trim(),
        CROP_AND_CUT_IN_THE_WINDOW,
        "{screen}"
    );
    assert!(vt.row(transport + 2).contains("160×90"), "{screen}");
    assert_eq!(b.screen().hand_offs, [], "no hand-off box:\n{screen}");
    let place = vt
        .graphics
        .iter()
        .rev()
        .find(|g| g.action() == "p")
        .expect("placed");
    assert_eq!(place.at, (1, frame + 1), "inside the view's frame");
    let end = text
        .rfind(pictures::DELETE_ALL)
        .expect("all deleted at the end");
    assert!(text[..end].contains("a=t,") && end < text.rfind(LEAVE).unwrap());
    // `F`: full screen in the browser — its title, F-key and status rows gone with the view's
    // own, the frame's region all of the terminal but the view's status row.
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("videos");
    std::fs::create_dir_all(&root).unwrap();
    indexed(&root, (160, 90), false).unwrap();
    let fx = kitty::browser_on(tmp, root);
    let keys = vec![
        plain(KeyCode::Down),
        plain(KeyCode::Enter),
        plain(KeyCode::Char('f')),
    ];
    let (_b, _tape, bytes) = kitty::picture_run(&fx, keys);
    let text = bytes.text();
    let mut vt = Vt::new(100, 30);
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    let screen = vt.text();
    let place = (vt.graphics.iter().rev())
        .find(|g| g.action() == "p")
        .expect("placed");
    assert_eq!(place.at, (0, 0), "{screen}");
    assert_eq!((place.get("c"), place.get("r")), (Some("100"), Some("29")));
    assert!(
        vt.row(29).contains("160×90"),
        "the view's status row last:\n{screen}"
    );
    for gone in ["Video Edit", "1Help", "xtools", CROP_AND_CUT_IN_THE_WINDOW] {
        assert!(!screen.contains(gone), "{gone} gone:\n{screen}");
    }
}

/// A tiny terminal in the browser (the must-fix bar), as TP-kitty's image test: the bar on the
/// video (its preview side, egui's) and Enter (its view in cells) at sizes too small for a frame's
/// inside — no panic, no hang, the view open only after Enter, no empty region declared.
#[test]
fn x7_video_a_tiny_terminal_in_the_browser_has_no_region_and_no_panic() {
    for (cols, rows) in [(8, 7), (8, 30), (100, 7), (10, 9), (9, 8)] {
        for keys in [
            vec![plain(KeyCode::Down)],
            vec![plain(KeyCode::Down), plain(KeyCode::Enter)],
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let root = std::fs::canonicalize(tmp.path()).unwrap().join("videos");
            std::fs::create_dir_all(&root).unwrap();
            if indexed(&root, (160, 90), false).is_none() {
                return;
            }
            let fx = kitty::browser_on(tmp, root);
            let enter = keys.len() == 2;
            let (b, _tape, _bytes) = kitty::picture_run_at(&fx, (cols, rows), keys);
            assert_eq!(
                fx.b.borrow().viewer_open(),
                enter,
                "{cols}×{rows}: the view open"
            );
            for p in &b.screen().pictures {
                assert!(
                    !p.at.is_empty(),
                    "{cols}×{rows}, Enter {enter}: an empty region: {p:?}"
                );
            }
        }
    }
}

/// 10 §8's measurement of X7-video, by hand in a release build (`cargo test --release --lib --
/// --ignored --exact gui::term::tests::video::x7_video_measures_each_protocol --nocapture`):
/// 3 s of a 640 × 360, 30 fps clip (ffmpeg's `testsrc2`; its `mandelbrot`, harder to pack; and
/// `testsrc2` under noise that changes every frame, the worst to pack) played on a local screen
/// through the null output, in an 82 × 29 terminal of 8 × 16 cells — the frame's inside 80 × 23
/// cells, 640 × 368 pixels, so the clip decodes at its own size; kitty and sixel again with
/// 16 × 32 cells (a HiDPI screen: 1280 × 736 pixels, the same decode) — by each protocol: the
/// frames written a second (a draw that sent a new frame), the bytes of such a draw and the
/// milliseconds it took (sopen's side: what it made and wrote, into memory; never a
/// terminal's drawing), and the frames the player dropped. The loop runs as the backend's: a pass
/// when one is due, its screen printed after it.
#[test]
#[ignore = "a measurement, run by hand in a release build"]
fn x7_video_measures_each_protocol() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(tools) = fixtures::tools() else {
        return;
    };
    for (name, source) in [
        ("testsrc2", "testsrc2=size=640x360:rate=30:duration=3"),
        ("mandelbrot", "mandelbrot=size=640x360:rate=30"),
        (
            "noisy",
            "testsrc2=size=640x360:rate=30:duration=3,noise=alls=20:allf=t",
        ),
    ] {
        let clip = tmp.path().join(format!("{name}.mp4"));
        fixtures::make(
            &tools,
            &[
                "-f", "lavfi", "-i", source, "-t", "3", "-c:v", "libx264", "-pix_fmt", "yuv420p",
            ],
            &clip,
        );
        let runs = ["kitty", "iterm2", "sixel", "blocks"].map(|p| (p, (8, 16)));
        let hidpi = ["kitty", "sixel"].map(|p| (p, (16, 32)));
        for (pictures, cell) in runs.into_iter().chain(hidpi) {
            let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
            let tape = Tape::default();
            {
                let mut s = tape.0.borrow_mut();
                s.size = (82, 29);
                s.cell = Some(cell);
            }
            let bytes = Bytes::default();
            let mut b = Backend::new(tape.clone(), bytes.clone(), skin(), true);
            b.pictures_set = pictures::setting(Some(pictures), None).unwrap();
            b.screen_in_force = Some(InForce {
                screen: Screen::Local,
                source: Source::Variable,
            });
            b.enter().unwrap();
            passes(
                &mut b,
                &mut win,
                vec![],
                Duration::from_millis(5),
                |b, w| w.frame_ready() && video_region(b).is_some(),
            );
            assert_eq!(win.decode(), Some((640, 360)));
            let mut events = pressed(&mut b, KeyCode::Char(' '));
            let mut last = video_region(&b).map(|(_, f)| f.key);
            let (mut frames, mut sent, mut took) = (0u64, 0usize, Duration::ZERO);
            let (mut first, mut end) = (None, Instant::now());
            let mut due = Instant::now();
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(3) && win.player().is_some()
                || started.elapsed() < Duration::from_millis(200)
            {
                if let Some(at) = b.asked.lock().unwrap().take() {
                    due = due.min(at);
                }
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                let passed = b.pass(&mut win, std::mem::take(&mut events)).unwrap();
                let from = bytes.0.borrow().len();
                let at = Instant::now();
                b.draw().unwrap();
                let spent = at.elapsed();
                let key = video_region(&b).map(|(_, f)| f.key);
                if key != last && key.is_some() {
                    (frames, sent, took) = (
                        frames + 1,
                        sent + bytes.0.borrow().len() - from,
                        took + spent,
                    );
                    first.get_or_insert(at);
                    end = at;
                }
                last = key;
                due = Instant::now() + passed.repaint.max(IDLE_FLOOR);
            }
            let dropped = win.player().map_or(0, |(_, d)| d);
            let secs = end.saturating_duration_since(first.unwrap()).as_secs_f64();
            println!(
                "x7-video {name:10} {pictures:6} cell {}x{} {:5.1} frames/s  {:8.0} B/frame  {:6.2} ms/frame  dropped {dropped}",
                cell.0,
                cell.1,
                (frames - 1) as f64 / secs,
                sent as f64 / frames as f64,
                took.as_secs_f64() * 1000.0 / frames as f64,
            );
        }
    }
}

/// A playback the window started — Space there, then F12 back to a terminal on a remote screen
/// (the in-process switch keeps the same window, 10 §7.2) — stops in the terminal's first pass:
/// no player, no more playback started, the frame where it stopped, and then no frame more sent.
#[test]
fn x7_video_playback_from_the_window_stops_back_on_a_remote_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let mut drv = Driver::new(800.0, 600.0);
    drv.until(&mut win, 30, |w| w.frame_ready() && w.mapped());
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    drv.until(&mut win, 30, |w| w.player().is_some());
    assert_eq!(win.plays(), 1);
    let (mut b, _tape, bytes) = video_backend(60, 20, Some(Screen::Remote));
    b.pass(&mut win, vec![]).unwrap();
    assert_eq!((win.player(), win.plays()), (None, 1), "stopped at once");
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let sent = |bytes: &Bytes| bytes.text().matches("a=t,").count();
    let before = sent(&bytes);
    let till = Instant::now() + Duration::from_millis(500);
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(20),
        |_, _| Instant::now() > till,
    );
    assert_eq!(sent(&bytes), before, "no frame more");
    assert_eq!((win.player(), win.plays()), (None, 1));
}

/// A picture whose left half is white and right half black: 2 s of 160 × 90 at 30 fps (H.264);
/// `None` (the test skips) without ffmpeg, or with one older than 6 — a failure under
/// `SOPEN_REQUIRE_FFMPEG`.
fn halves(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    if crate::ffmpeg::fixtures::ffmpeg_major(&tools).is_some_and(|m| m < 6) {
        // A turn needs ffmpeg 6 (`-display_rotation`): a skip here, a failure where ffmpeg is
        // required (CI).
        assert!(
            std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_none(),
            "SOPEN_REQUIRE_FFMPEG is set but this ffmpeg cannot show a turn (it needs 6)"
        );
        eprintln!("skipping: this ffmpeg cannot show a turn");
        return None;
    }
    let path = dir.join("halves.mp4");
    let picture = "color=black:s=160x90:r=30:d=2,drawbox=x=0:y=0:w=80:h=90:color=white:t=fill";
    let args = [
        "-f", "lavfi", "-i", picture, "-c:v", "libx264", "-pix_fmt", "yuv420p",
    ];
    fixtures::make(&tools, &args, &path);
    Some(path)
}

/// `R` / `L` in a terminal (VW-orient, X7-video) turn the picture as in the window: decoded
/// turned, at the turned shape's fit in the region — 90 × 160 for the 160 × 90 clip in a 58 × 14
/// cell region of 8 × 16 cells (464 × 224 pixels) — its white left half on top after `R`, at the
/// bottom after `L` from the file's own; `L` back gives the file's.
#[test]
fn x7_video_r_and_l_turn_the_frame_in_a_terminal() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = halves(tmp.path()) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let (mut b, _tape, _bytes) = video_backend(60, 20, Some(Screen::Local));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| w.frame_ready() && video_region(b).is_some(),
    );
    let at = |p: &cells::Picture, fx: f32, fy: f32| {
        let (w, h) = p.pixels.dimensions();
        let x = ((w as f32 * fx) as u32).min(w - 1);
        let y = ((h as f32 * fy) as u32).min(h - 1);
        p.pixels.get_pixel(x, y).0[0] > 128
    };
    let frame = |b: &Backend<Tape, Bytes>| video_region(b).unwrap().1;
    let white = frame(&b);
    assert!(
        at(&white, 0.25, 0.5) && !at(&white, 0.75, 0.5),
        "left white"
    );
    let r = pressed(&mut b, KeyCode::Char('r'));
    passes(&mut b, &mut win, r, Duration::from_millis(5), |b, w| {
        w.frame_ready() && video_region(b).is_some_and(|(_, f)| f.pixels.dimensions() == (90, 160))
    });
    assert_eq!(win.decode(), Some((90, 160)));
    let turned = frame(&b);
    assert!(
        at(&turned, 0.5, 0.25) && !at(&turned, 0.5, 0.75),
        "a quarter clockwise: white on top"
    );
    for _ in 0..2 {
        let l = pressed(&mut b, KeyCode::Char('l'));
        let want = win.decode();
        passes(&mut b, &mut win, l, Duration::from_millis(5), |b, w| {
            w.frame_ready()
                && w.decode() != want
                && video_region(b).is_some_and(|(_, f)| Some(f.pixels.dimensions()) == w.decode())
        });
    }
    let back = frame(&b);
    assert_eq!(win.decode(), Some((90, 160)));
    assert!(
        !at(&back, 0.5, 0.25) && at(&back, 0.5, 0.75),
        "a quarter counter-clockwise of the file's: white at the bottom"
    );
}

/// X7-video: a video's frame is drawn by every protocol as a picture is — iTerm2's image and a
/// sixel written at the region's top-left cell (the first frame, then each played one over the
/// same cells, none of the cells under it printed between), half blocks the region's cells
/// themselves (`▀`, the frame's grey) — where kitty's is placed (the tests above).
#[test]
fn x7_video_every_protocol_draws_the_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), false) else {
        return;
    };
    for protocol in ["iterm2", "sixel", "blocks"] {
        let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
        let tape = Tape::default();
        {
            let mut s = tape.0.borrow_mut();
            s.size = (60, 20);
            s.cell = Some((8, 16));
        }
        let bytes = Bytes::default();
        let mut b = Backend::new(tape.clone(), bytes.clone(), skin(), true);
        b.pictures_set = pictures::setting(Some(protocol), None).unwrap();
        b.screen_in_force = Some(InForce {
            screen: Screen::Local,
            source: Source::Variable,
        });
        b.enter().unwrap();
        passes(
            &mut b,
            &mut win,
            vec![],
            Duration::from_millis(5),
            |b, w| w.frame_ready() && video_region(b).is_some(),
        );
        let vt = bytes.vt(60, 20);
        if protocol == "blocks" {
            assert_eq!(
                vt.cell(30, 8).symbol,
                pictures::blocks::UPPER,
                "{}",
                vt.text()
            );
            let space = pressed(&mut b, KeyCode::Char(' '));
            passes(
                &mut b,
                &mut win,
                space,
                Duration::from_millis(5),
                |_, w| matches!(w.shown(), Some(((pts, None), _)) if pts > 0.5),
            );
            b.pass(&mut win, vec![]).unwrap();
            b.draw().unwrap();
            let vt = bytes.vt(60, 20);
            let grey = index_of(win.shown().unwrap().1) as u8 * 4;
            let cell = vt.cell(30, 8);
            assert_eq!(
                cell.fg,
                Ink::Rgb(egui::Color32::from_gray(grey)),
                "{protocol}"
            );
            continue;
        }
        let first = vt.images.len();
        assert!(first >= 1, "{protocol}: written");
        let image = vt.images.last().unwrap();
        assert_eq!(
            (image.cells.x, image.cells.y),
            (1, 1),
            "{protocol}: {image:?}"
        );
        assert_eq!(image.sixel, protocol == "sixel");
        // Played until 5 frames more are written (waited for, never counted against a clock: a
        // debug build's sixel encoder under load takes its time).
        let space = pressed(&mut b, KeyCode::Char(' '));
        let from = bytes.0.borrow().len();
        let written = |bytes: &Bytes| {
            let played = &bytes.text()[from..];
            played.matches("\x1bP0;1;0q").count() + played.matches("\x1b]1337;File=").count()
        };
        passes(&mut b, &mut win, space, Duration::from_millis(5), |_, _| {
            written(&bytes) >= 5
        });
        let vt = bytes.vt(60, 20);
        assert!(
            vt.images.len() >= first + 5,
            "{protocol}: each frame written"
        );
        assert!(
            (vt.images[first..].iter()).all(|i| (i.cells.x, i.cells.y) == (1, 1)),
            "{protocol}: over the same cells"
        );
        assert!(
            vt.held().len() >= 58 * 13,
            "{protocol}: the last frame holds its cells: {}",
            vt.held().len()
        );
        // Nothing printed in the frame's rows (2–15) between two frames — no glyph, no blank:
        // only the pictures written there; the transport row's clock is below them.
        let played = bytes.text()[from..].to_string();
        for (at, _) in played.match_indices("\x1b[") {
            let rest = &played[at + 2..];
            let Some(end) = rest.find(|c: char| !(c.is_ascii_digit() || c == ';')) else {
                continue;
            };
            let (params, last) = (&rest[..end], &rest[end..]);
            let Some((row, _)) = params.split_once(';') else {
                continue;
            };
            let row: u16 = row.parse().unwrap();
            let printed = last.starts_with('H') && !last[1..].starts_with('\x1b');
            assert!(
                !(printed && (2..=15).contains(&row)),
                "{protocol}: a cell of the frame's rows printed between two frames: {:?}",
                &played[at..(at + 40).min(played.len())]
            );
        }
    }
}

/// The index a frame whose grey is its index × 2 carries ([`fixtures::chaptered`],
/// [`ten_seconds`]).
fn index_of_2n(rgba: &[u8]) -> i64 {
    (f64::from(rgba[0]) / 2.0).round() as i64
}

/// 10 s of 160 × 90 at 10 fps whose frame `n` is grey `2n` (FFV1, lossless) with a tone (PCM):
/// long enough that no playback of a test reaches its end, and loops, on a slow runner too.
fn ten_seconds(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("ten.mkv");
    let picture = "color=black:s=160x90:r=10:d=10,format=rgb24,geq=r='2*N':g='2*N':b='2*N'";
    let args = [
        "-f",
        "lavfi",
        "-i",
        picture,
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=10",
        "-c:v",
        "ffv1",
        "-pix_fmt",
        "bgr0",
        "-c:a",
        "pcm_s16le",
    ];
    fixtures::make(&tools, &args, &path);
    Some(path)
}

/// `win`'s status row in the last pass's screen of `bytes` (the row that names the file).
fn status_row(bytes: &Bytes, (cols, rows): (u16, u16)) -> String {
    let vt = bytes.vt(cols, rows);
    vt.row(row_with(&vt, rows, "160×90"))
}

/// PL-transport in the terminal (17 §7 A3, 10 §8): the player's keys as the terminal sends them
/// act on a local screen as in the window — ↓ the volume (heard at once: the output's gain, no
/// restart), Shift+M (`M` with Shift) the mute, the speed's characters (a restart at the playhead
/// through `play()`, the mute carried into it), Home (on from the start), End (the last frame,
/// stopped), PgUp (no chapters: 60 s back, the start) — each said on the status row, where the
/// speed and the volume then stay (17 §6). Its sound goes to a recorder, never a device.
#[test]
fn x7_video_transport_keys_on_a_local_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = ten_seconds(tmp.path()) else {
        return;
    };
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let size = (100, 20);
    let (mut b, _tape, bytes) = video_backend(size.0, size.1, Some(Screen::Local));
    let gap = Duration::from_millis(5);
    passes(&mut b, &mut win, vec![], gap, |b, w| {
        w.frame_ready() && video_region(b).is_some()
    });
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(&mut b, &mut win, space, gap, |_, w| w.player().is_some());
    let down = pressed(&mut b, KeyCode::Down);
    passes(&mut b, &mut win, down, gap, |_, w| w.sound().1 == 95);
    assert_eq!((win.playing(), win.plays()), (Some((1.0, Some(0.95))), 1));
    assert!(status_row(&bytes, size).contains("volume 95 %"));
    let shift_m = b.take(&key(KeyCode::Char('M'), KeyModifiers::SHIFT)).0;
    passes(&mut b, &mut win, shift_m, gap, |_, w| w.sound().2);
    assert_eq!((win.playing(), win.plays()), (Some((1.0, Some(0.0))), 1));
    assert!(status_row(&bytes, size).contains("muted"));
    // The speed: `[` ×0.9 — a restart at the playhead, still muted — then the others, `{` as the
    // terminal sends it (no Shift), `₩` alone as text.
    let cases = [
        ('[', 0.9, "speed 0.9×"),
        ('{', 0.45, "speed 0.45×"),
        ('}', 0.9, "speed 0.9×"),
        (']', 0.99, "speed 0.99×"),
        ('\\', 1.0, "speed 1×"),
        ('}', 2.0, "speed 2×"),
        ('₩', 1.0, "speed 1×"),
    ];
    for (k, (c, speed, said)) in cases.into_iter().enumerate() {
        let typed = pressed(&mut b, KeyCode::Char(c));
        passes(&mut b, &mut win, typed, gap, |_, w| {
            (w.sound().0 - speed).abs() < 1e-9
        });
        let playing = win.playing().unwrap();
        assert!((playing.0 - speed).abs() < 1e-9, "{c}: {playing:?}");
        assert_eq!(
            playing.1,
            Some(0.0),
            "{c}: muted from the restart's first sample"
        );
        assert_eq!(win.plays(), 2 + k, "{c}: started again");
        assert_eq!(win.status(), (said.to_string(), false));
    }
    let home = pressed(&mut b, KeyCode::Home);
    let plays = win.plays();
    passes(&mut b, &mut win, home, gap, |_, w| w.plays() > plays);
    assert!(win.player().is_some(), "Home: on from the start");
    let end = pressed(&mut b, KeyCode::End);
    passes(&mut b, &mut win, end, gap, |_, w| {
        w.player().is_none() && w.frame_ready()
    });
    assert_eq!(win.playhead(), win.ends().1);
    assert_eq!(
        index_of_2n(win.shown().unwrap().1),
        99,
        "the last frame, stopped"
    );
    let page_up = pressed(&mut b, KeyCode::PageUp);
    passes(&mut b, &mut win, page_up, gap, |b, w| {
        w.frame_ready() && video_region(b).is_some_and(|(_, f)| index_of_2n(f.pixels.as_raw()) == 0)
    });
    assert_eq!(win.playhead(), 0.0, "60 s back: the start");
    assert!(
        status_row(&bytes, size).contains("muted"),
        "kept on the row"
    );
    assert_eq!(
        output.opens.load(std::sync::atomic::Ordering::SeqCst),
        win.plays() as u64
    );
}

/// 17 §7 A5 (rule 3, 10 §8): on a remote screen none of the player's keys starts anything — no
/// player, no audio output opened: the volume, the mute and the speed change nothing and say
/// `F12 plays it in the window`, as Space does; PgDn (60 s on), Home and End move the paused
/// frame.
#[test]
fn x7_video_transport_a5_a_remote_screen_starts_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), true) else {
        return;
    };
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let (mut b, _tape, _bytes) = video_backend(100, 20, Some(Screen::Remote));
    let gap = Duration::from_millis(5);
    passes(&mut b, &mut win, vec![], gap, |b, w| {
        w.frame_ready() && video_region(b).is_some()
    });
    let heard = [
        plain(KeyCode::Up),
        plain(KeyCode::Down),
        key(KeyCode::Char('M'), KeyModifiers::SHIFT),
        plain(KeyCode::Char('[')),
        plain(KeyCode::Char(']')),
        plain(KeyCode::Char('{')),
        plain(KeyCode::Char('}')),
        plain(KeyCode::Char('\\')),
        plain(KeyCode::Char('₩')),
        plain(KeyCode::Char(' ')),
    ];
    for ev in heard {
        // Each key's own line: the row emptied before it.
        win.clear_status();
        let events = b.take(&ev).0;
        passes(&mut b, &mut win, events, gap, |_, w| {
            !w.status().0.is_empty()
        });
        assert_eq!(
            win.status(),
            (PLAYS_IN_THE_WINDOW.to_string(), false),
            "{ev:?}"
        );
        assert_eq!(win.sound(), (1.0, 100, false), "{ev:?}: nothing changed");
    }
    for (code, index) in [
        (KeyCode::PageDown, 59),
        (KeyCode::Home, 0),
        (KeyCode::End, 59),
    ] {
        let events = pressed(&mut b, code);
        passes(&mut b, &mut win, events, gap, |b, w| {
            w.frame_ready()
                && video_region(b).is_some_and(|(_, f)| index_of(f.pixels.as_raw()) == index)
        });
    }
    let till = Instant::now() + Duration::from_millis(300);
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(20),
        |_, _| Instant::now() > till,
    );
    assert_eq!((win.plays(), win.player()), (0, None), "no player started");
    assert_eq!(output.opens.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// 17 §7 A4 and A9 in the terminal: PgDn / PgUp go between a file's chapters — its timestamps
/// from 2 s on, each chapter at its time into the file — named on the status row with the frame
/// of each on screen; `{` as the terminal sends it (its key with no Shift, and its text) halves
/// the speed, and so does its text alone; `₩` gives 1× again.
#[test]
fn x7_video_transport_chapters_and_the_typed_speed() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = fixtures::chaptered(tmp.path()) else {
        return;
    };
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Null);
    let size = (100, 20);
    let (mut b, _tape, bytes) = video_backend(size.0, size.1, Some(Screen::Local));
    let gap = Duration::from_millis(5);
    passes(&mut b, &mut win, vec![], gap, |b, w| {
        w.frame_ready() && video_region(b).is_some()
    });
    let steps = [
        (KeyCode::PageDown, "chapter 2/3 — Two", 30),
        (KeyCode::PageDown, "chapter 3/3 — Three", 75),
        (KeyCode::PageUp, "chapter 2/3 — Two", 30),
    ];
    for (code, said, index) in steps {
        let events = pressed(&mut b, code);
        passes(&mut b, &mut win, events, gap, |b, w| {
            w.frame_ready()
                && video_region(b).is_some_and(|(_, f)| index_of_2n(f.pixels.as_raw()) == index)
        });
        assert_eq!(win.status(), (said.to_string(), false));
        assert!(status_row(&bytes, size).contains(said), "{said}");
    }
    let curly = pressed(&mut b, KeyCode::Char('{'));
    let no_shift = |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::OpenCurlyBracket, pressed: true, modifiers, .. } if !modifiers.shift);
    assert!(curly.iter().any(no_shift), "its key, no Shift: {curly:?}");
    assert!(curly.contains(&egui::Event::Text("{".into())), "its text");
    passes(&mut b, &mut win, curly, gap, |_, w| w.sound().0 == 0.5);
    assert!(status_row(&bytes, size).contains("speed 0.5×"));
    let alone = vec![egui::Event::Text("{".into())];
    passes(&mut b, &mut win, alone, gap, |_, w| w.sound().0 == 0.25);
    let won = pressed(&mut b, KeyCode::Char('₩'));
    assert_eq!(won, [egui::Event::Text("₩".into())], "text alone");
    passes(&mut b, &mut win, won, gap, |_, w| w.sound().0 == 1.0);
    assert_eq!(win.plays(), 0);
}

/// The player's keys in a video's view in the browser (10 §8): the browser's viewer keys and its
/// key hooks in front of the window take none of them — `[` and `{` as the terminal sends them,
/// ↑ and PgDn reach the view: its status row says the volume and keeps the speed, its clock at
/// the last frame (no chapters: 60 s on, past the end, as End). Nothing plays (the browser's
/// window has the device: no Space).
#[test]
fn x7_video_transport_keys_in_the_browsers_view() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("videos");
    std::fs::create_dir_all(&root).unwrap();
    if indexed(&root, (160, 90), false).is_none() {
        return;
    }
    let fx = kitty::browser_on(tmp, root);
    let keys = vec![
        plain(KeyCode::Down),
        plain(KeyCode::Enter),
        plain(KeyCode::Char('[')),
        plain(KeyCode::Char('{')),
        // At 100 % already: the run's volume stays where every other test has it.
        plain(KeyCode::Up),
        plain(KeyCode::PageDown),
    ];
    let (_b, _tape, bytes) = kitty::picture_run(&fx, keys);
    let text = bytes.text();
    let mut vt = Vt::new(100, 30);
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    let screen = vt.text();
    let status = vt.row(row_with(&vt, 30, "160×90"));
    assert!(
        status.contains("volume 100 %") && status.contains("speed 0.45×"),
        "the status row: {status:?}\n{screen}"
    );
    assert!(
        screen.contains("0:01.97 / 0:02.00"),
        "at the last frame:\n{screen}"
    );
}

// ---- PL-tracks (17 §5) in the terminal ----

/// 10 s of 160 × 90 at 10 fps (FFV1) with two audio streams (PCM): a 440 Hz one marked default,
/// then an 880 Hz one in Korean (`kor`), not marked — the first pick is the first.
fn two_streams(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("two.mkv");
    let korean = fixtures::Tone {
        language: Some("kor"),
        ..fixtures::Tone::of(880, 2, false)
    };
    let first = fixtures::Tone::of(440, 2, true);
    fixtures::tracks(&tools, &path, 10, true, &[first, korean]);
    Some(path)
}

/// `#` in the terminal (17 §5, 10 §8): it arrives as its text alone — egui has no key for it —
/// and on a local screen steps the stream as in the window: paused, nothing starts; playing, the
/// playback starts again at the playhead; the status row says `audio 2/2 — kor`, then keeps
/// `audio 2/2` after what the file is while it is not the first pick. Its sound goes to a recorder.
#[test]
fn x7_video_pl_tracks_hash_on_a_local_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = two_streams(tmp.path()) else {
        return;
    };
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let size = (100, 20);
    let (mut b, _tape, bytes) = video_backend(size.0, size.1, Some(Screen::Local));
    let gap = Duration::from_millis(5);
    passes(&mut b, &mut win, vec![], gap, |b, w| {
        w.frame_ready() && video_region(b).is_some()
    });
    assert_eq!(win.track(), Some(0), "the first pick");
    let hash = pressed(&mut b, KeyCode::Char('#'));
    assert_eq!(hash, [egui::Event::Text("#".into())], "its text alone");
    passes(&mut b, &mut win, hash, gap, |_, w| w.track() == Some(1));
    assert_eq!(win.status(), ("audio 2/2 — kor".to_string(), false));
    assert_eq!(win.plays(), 0, "paused: nothing starts");
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(&mut b, &mut win, space, gap, |_, w| w.player().is_some());
    let hash = pressed(&mut b, KeyCode::Char('#'));
    passes(&mut b, &mut win, hash, gap, |_, w| w.track() == Some(0));
    assert_eq!(win.plays(), 2, "started again");
    let hash = pressed(&mut b, KeyCode::Char('#'));
    passes(&mut b, &mut win, hash, gap, |_, w| w.track() == Some(1));
    assert_eq!(win.plays(), 3);
    win.clear_status();
    passes(&mut b, &mut win, vec![], gap, |_, _| {
        status_row(&bytes, size).contains("audio 2/2")
    });
    assert_eq!(output.opens.load(std::sync::atomic::Ordering::SeqCst), 3);
}

/// 17 §7 A5 for `#`: on a remote screen it says `F12 plays it in the window`, as Space does, and
/// changes nothing — the stream stays the first pick, no player, no audio output opened.
#[test]
fn x7_video_pl_tracks_hash_on_a_remote_screen_starts_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = two_streams(tmp.path()) else {
        return;
    };
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let (mut b, _tape, _bytes) = video_backend(100, 20, Some(Screen::Remote));
    let gap = Duration::from_millis(5);
    passes(&mut b, &mut win, vec![], gap, |b, w| {
        w.frame_ready() && video_region(b).is_some()
    });
    win.clear_status();
    let hash = pressed(&mut b, KeyCode::Char('#'));
    passes(&mut b, &mut win, hash, gap, |_, w| !w.status().0.is_empty());
    assert_eq!(win.status(), (PLAYS_IN_THE_WINDOW.to_string(), false));
    assert_eq!(win.track(), Some(0), "nothing changed");
    let till = Instant::now() + Duration::from_millis(300);
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(20),
        |_, _| Instant::now() > till,
    );
    assert_eq!((win.plays(), win.player()), (0, None), "no player started");
    assert_eq!(output.opens.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// `#` in a video's view in the browser (10 §8): the browser's viewer keys and its key hooks take
/// none of it — the view's status row says the second stream, and keeps saying it.
#[test]
fn x7_video_pl_tracks_hash_in_the_browsers_view() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("videos");
    std::fs::create_dir_all(&root).unwrap();
    if two_streams(&root).is_none() {
        return;
    }
    let fx = kitty::browser_on(tmp, root);
    let keys = vec![
        plain(KeyCode::Down),
        plain(KeyCode::Enter),
        plain(KeyCode::Char('#')),
    ];
    let (_b, _tape, bytes) = kitty::picture_run(&fx, keys);
    let text = bytes.text();
    let mut vt = Vt::new(100, 30);
    vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
    let screen = vt.text();
    let status = vt.row(row_with(&vt, 30, "160×90"));
    assert!(
        status.contains("audio 2/2"),
        "the status row: {status:?}\n{screen}"
    );
}

// ---- PL-loop-list (17 §5–§6) in the terminal ----

/// 12 s of 160 × 90 at 10 fps whose frame `n` is grey `2n` (FFV1) with a tone (PCM): long enough
/// for resume's 5 s guards at both ends.
fn twelve_seconds(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("twelve.mkv");
    let picture = "color=black:s=160x90:r=10:d=12,format=rgb24,geq=r='2*N':g='2*N':b='2*N'";
    let args = [
        "-f",
        "lavfi",
        "-i",
        picture,
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=12",
        "-c:v",
        "ffv1",
        "-pix_fmt",
        "bgr0",
        "-c:a",
        "pcm_s16le",
    ];
    fixtures::make(&tools, &args, &path);
    Some(path)
}

/// 17 §5's A-B loop in a terminal (A3, a local screen): a playback started inside the selection
/// loops it — from In again — its sound to a recorder; one started outside plays on past Out.
#[test]
fn x7_video_pl_loop_the_selection_on_a_local_screen() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = ten_seconds(tmp.path()) else {
        return;
    };
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let (mut b, _tape, _bytes) = video_backend(100, 20, Some(Screen::Local));
    let gap = Duration::from_millis(5);
    passes(&mut b, &mut win, vec![], gap, |b, w| {
        w.frame_ready() && video_region(b).is_some()
    });
    win.select(1.2, 1.0, 2.0);
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(&mut b, &mut win, space, gap, |_, w| w.plays() >= 2);
    assert_eq!(win.played_from(), (1.0, true), "from In again");
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(&mut b, &mut win, space, gap, |_, w| w.player().is_none());
    win.select(0.2, 1.0, 2.0);
    let plays = win.plays();
    let space = pressed(&mut b, KeyCode::Char(' '));
    passes(&mut b, &mut win, space, gap, |_, w| w.playhead() > 2.3);
    assert_eq!(win.plays(), plays + 1, "on past Out");
    assert_eq!(win.played_from(), (0.2, false));
    assert!(output.opens.load(std::sync::atomic::Ordering::SeqCst) >= 2);
}

/// 17 §7 A5 for resume (10 §8): on a remote screen a file opened again shows the paused frame
/// where it was left, said on its status row — no player, no audio output opened.
#[test]
fn x7_video_pl_resume_a5_on_a_remote_screen_the_paused_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = twelve_seconds(tmp.path()) else {
        return;
    };
    let state = tmp.path().join("state");
    let stat = std::fs::metadata(&clip).unwrap();
    let key = crate::gui::media::resume::Key {
        host: crate::cache::LOCAL_HOST.to_string(),
        path: clip.to_str().unwrap().to_string(),
        size: stat.len(),
        mtime: stat.modified().unwrap(),
    };
    let now = std::time::SystemTime::now();
    crate::gui::media::resume::write(&state, &key, Some(6.0), now).unwrap();
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    win.resume_in(&state);
    let (mut b, _tape, bytes) = video_backend(100, 20, Some(Screen::Remote));
    passes(
        &mut b,
        &mut win,
        vec![],
        Duration::from_millis(5),
        |b, w| {
            w.looked()
                && w.frame_ready()
                && video_region(b).is_some_and(|(_, f)| index_of_2n(f.pixels.as_raw()) == 60)
        },
    );
    assert_eq!(win.playhead(), 6.0);
    assert_eq!(
        win.status(),
        ("resumed at 0:06 · Home: from the start".to_string(), false)
    );
    assert!(status_row(&bytes, (100, 20)).contains("resumed at 0:06"));
    assert_eq!((win.plays(), win.player()), (0, None), "nothing plays");
    assert_eq!(output.opens.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// A folder of two videos of other sizes with an image between, in the list's order a, b, c.
fn two_videos(root: &Path) -> bool {
    std::fs::create_dir_all(root).unwrap();
    if indexed(root, (160, 90), false).is_none() {
        return false;
    }
    std::fs::rename(root.join("clip-160x90.mkv"), root.join("a.mkv")).unwrap();
    image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
        .save(root.join("b.png"))
        .unwrap();
    indexed(root, (128, 72), false).unwrap();
    std::fs::rename(root.join("clip-128x72.mkv"), root.join("c.mkv")).unwrap();
    true
}

/// 17 §5's `<` / `>` in a video's view in the browser, in the terminal (A3), as the terminal
/// sends `>` (its character): the folder's next video — the image skipped — its frame and status
/// row on screen; on a remote screen (A5) the same, nothing played: its first frame, the screen
/// named on its status row.
#[test]
fn x7_video_pl_step_in_the_browsers_view_local_and_remote() {
    for screen in [Screen::Local, Screen::Remote] {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap().join("videos");
        if !two_videos(&root) {
            return;
        }
        let fx = kitty::browser_on(tmp, root);
        let (mut b, tape, bytes) = super::backend(&fx, 100, 30, false);
        {
            let mut s = tape.0.borrow_mut();
            s.graphics = true;
            s.cell = Some((8, 16));
            s.stop = Some(libc::SIGTERM);
        }
        b.screen_in_force = Some(InForce {
            screen,
            source: Source::Variable,
        });
        let keys = vec![
            plain(KeyCode::Down),
            plain(KeyCode::Enter),
            plain(KeyCode::Char('>')),
        ];
        assert_eq!(
            super::play(&mut b, &tape, &fx, keys),
            End::Signal(libc::SIGTERM)
        );
        let text = bytes.text();
        let mut vt = Vt::new(100, 30);
        vt.feed(&text.as_bytes()[..text.rfind(LEAVE).unwrap()]);
        let screen_text = vt.text();
        let status = vt.row(row_with(&vt, 30, "128×72"));
        assert!(
            !screen_text.contains("160×90"),
            "{screen:?}: stepped:\n{screen_text}"
        );
        assert!(
            status.contains("remote") == (screen == Screen::Remote),
            "{screen:?}: {status:?}"
        );
        assert!(
            screen_text.contains("Play"),
            "{screen:?}: not playing:\n{screen_text}"
        );
    }
}

/// The window-level half of A5's step: on a remote screen `>` asks the host for the next file
/// and nothing plays.
#[test]
fn x7_video_pl_step_a5_asks_the_host_and_plays_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(clip) = indexed(tmp.path(), (160, 90), true) else {
        return;
    };
    let output = Recorder::new();
    let mut win = TestWindow::open(&clip, tmp.path(), Sink::Recording(output));
    let (mut b, _tape, _bytes) = video_backend(100, 20, Some(Screen::Remote));
    let gap = Duration::from_millis(5);
    passes(&mut b, &mut win, vec![], gap, |b, w| {
        w.frame_ready() && video_region(b).is_some()
    });
    let step = pressed(&mut b, KeyCode::Char('>'));
    b.pass(&mut win, step).unwrap();
    assert_eq!(Window::take_step(&mut win), Some(1));
    let step = pressed(&mut b, KeyCode::Char('<'));
    b.pass(&mut win, step).unwrap();
    assert_eq!(Window::take_step(&mut win), Some(-1));
    assert_eq!((win.plays(), win.player()), (0, None));
    assert_eq!(output.opens.load(std::sync::atomic::Ordering::SeqCst), 0);
}
