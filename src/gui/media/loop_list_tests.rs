//! PL-loop-list (17 §5): the selection's A-B loop, `<` / `>` through the folder's videos and
//! sounds, resume and a dropped file — in the media window, driven by real input events through
//! its `ui`. Its sound goes to a stand-in output (`Sink::Null`, `Sink::Recording`), never a
//! device; resume's state file is in the test's own folder. Needs ffmpeg. No test bounds how late
//! a frame or a pass is: they wait (with a ceiling for a hang) and check what came.

use super::*;
use crate::gui::testkit::Driver;
use crate::remote::{LocalFs, RemoteFs};
use eframe::egui::{Event, Key, Modifiers};

/// `secs` s (at most 8) of 160 × 90 at 30 fps whose frame `n` is grey `n` (FFV1, lossless: the
/// grey read back is the index, [`index_of`]) with a tone (PCM), at `dir`/`name`. `None` (the test
/// skips) without ffmpeg.
pub(super) fn indexed(dir: &Path, name: &str, secs: u32) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join(name);
    let picture = format!("color=black:s=160x90:r=30:d={secs},format=rgb24,geq=r='N':g='N':b='N'");
    let tone = format!("sine=frequency=440:sample_rate=48000:duration={secs}");
    let args = [
        "-f",
        "lavfi",
        "-i",
        &picture,
        "-f",
        "lavfi",
        "-i",
        &tone,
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

/// The index an [`indexed`] frame's pixel carries.
pub(super) fn index_of(rgba: &[u8]) -> i64 {
    i64::from(rgba[0])
}

/// The window on `path` as `open` makes it, its sound to `sink`, a volume of its own, and the
/// kit's driver — passes run until its frame (or its waveform) is on screen.
pub(super) fn window(path: &Path, dir: &Path, sink: Sink) -> (MediaWindow, Driver) {
    let media = Media::probe(path).unwrap();
    let abs = path.to_str().unwrap().to_string();
    let mut fs = LocalFs::new();
    let at = fs.stat(&abs).unwrap();
    let origin = Origin::new(Box::new(fs), None, None, abs, at);
    let file = MediaFile::new(origin, &dir.join("cache"));
    let mut win = MediaWindow::new(
        media,
        file,
        dir.join("work"),
        Marks::default(),
        Selection::default(),
        Vec::new(),
    );
    win.sink = sink;
    win.volume = Box::leak(Box::new(AtomicU32::new(100)));
    let mut drv = Driver::new(900.0, 600.0);
    settle(&mut drv, &mut win);
    (win, drv)
}

/// Passes until the window's frame or waveform is on screen and what an earlier session left
/// is listed.
pub(super) fn settle(drv: &mut Driver, win: &mut MediaWindow) {
    drv.until(win, 30, |w| {
        w.timeline_rect.is_some()
            && (w.audio_only() && w.painted || w.frame_ready())
            && w.recovering.is_none()
    });
}

/// The index of the frame on screen.
fn shown(win: &MediaWindow) -> i64 {
    index_of(&win.shown_rgba)
}

/// 17 §5's A-B loop (08 §4a): with the loop on (a video's default) and a selection, a playback
/// started inside it plays In → Out and loops there — from In again, never from 0: every frame
/// shown is one of the selection's, and the second pass starts at In. (The clip is 8 s: no wait
/// here can reach its end.)
#[test]
fn pl_loop_a_playback_started_inside_the_selection_loops_it() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "eight.mkv", 8) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    assert!(win.looping, "a video loops by default");
    win.marks = Marks {
        t: 1.2,
        in_s: Some(1.0),
        out_s: Some(2.0),
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    assert!(win.player.is_some() && win.looped, "it loops the selection");
    let mut seen = Vec::new();
    // A playback's frames (no source frame of their own: a paused one has it).
    let played = |w: &MediaWindow| w.tex_at.filter(|(_, key)| key.is_none());
    drv.until(&mut win, 30, |w| {
        if w.player.is_some() && played(w).is_some() {
            seen.push((w.plays, index_of(&w.shown_rgba), w.marks.t));
        }
        w.plays >= 2 && played(w).is_some_and(|(t, _)| (1.0..1.5).contains(&t))
    });
    assert_eq!(win.played_from, 1.0, "from In again, not from 0");
    for (plays, index, t) in &seen {
        assert!(
            (30..60).contains(index) && *t <= 2.0 + 1e-9,
            "pass {plays}: frame {index} at {t} s is out of the selection"
        );
    }
}

/// Space from outside the selection does not loop it (17 §5: a selection made for a cut does
/// not change Space from elsewhere): the playback plays through In and Out and on, as before.
#[test]
fn pl_loop_space_from_outside_the_selection_plays_on_past_it() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "eight.mkv", 8) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    win.marks = Marks {
        t: 0.2,
        in_s: Some(1.0),
        out_s: Some(2.0),
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    assert!(!win.looped);
    drv.until(&mut win, 30, |w| w.marks.t > 2.4);
    assert_eq!(win.plays, 1, "not started again at Out");
    assert!(win.player.is_some(), "plays on");
    drv.until(&mut win, 30, |w| w.tex_at.is_some_and(|(t, _)| t > 2.3));
    assert!(shown(&win) > 66, "a frame past Out: {}", shown(&win));
}

/// A whole playback stays whole through a restart inside the selection: started before In
/// (0.2 s, the selection from 0.3 s to the end), a speed key once the playhead is inside it
/// starts the playback again there (17 §3 rule 3) — inside, whatever the pace, as the selection
/// runs to the end — and that playback still loops nothing: at the end it wraps to 0, the whole
/// file's start, not to In. (8 s at 1.1×: no lag bound, only the hang's ceiling.)
#[test]
fn pl_loop_a_restart_inside_the_selection_keeps_a_whole_playback_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "eight.mkv", 8) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    win.marks = Marks {
        t: 0.2,
        in_s: Some(0.3),
        out_s: None,
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    assert!(!win.looped, "started before In: whole");
    drv.until(&mut win, 30, |w| w.marks.t > 0.4);
    // Every count from here on is the playback's before the key (a pass long enough for the
    // file's end to come first is the machine's, not the build's).
    let plays = win.plays;
    // `]`, as the window sends it.
    let event = |pressed| Event::Key {
        key: Key::CloseBracket,
        physical_key: Some(Key::CloseBracket),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    drv.frame(
        &mut win,
        vec![event(true), Event::Text("]".into())],
        Modifiers::NONE,
    );
    drv.frame(&mut win, vec![event(false)], Modifiers::NONE);
    assert_eq!(win.plays, plays + 1, "the speed started it again");
    let (from, end) = (win.played_from, win.length());
    assert!((0.3..end).contains(&from), "inside the selection: {from}");
    assert!(!win.looped, "the restart keeps it whole");
    drv.until(&mut win, 30, |w| w.plays == plays + 2);
    assert_eq!(
        (win.played_from, win.looped),
        (0.0, false),
        "the whole's wrap"
    );
}

/// Esc clears the selection while a playback loops it (17 §5): the playback goes on from the
/// playhead as a whole one — started again there through `play()`, as Delete leaves it — and
/// plays on past the old Out.
#[test]
fn pl_loop_esc_while_it_loops_plays_on_from_the_playhead() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "eight.mkv", 8) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    win.marks = Marks {
        t: 1.2,
        in_s: Some(1.0),
        out_s: Some(2.0),
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    assert!(win.looped);
    drv.until(&mut win, 30, |w| w.marks.t > 1.3);
    // (The loop may have come round meanwhile: counted from here.)
    let plays = win.plays;
    drv.key(&mut win, Key::Escape, Modifiers::NONE);
    assert!(!win.marks.selected(), "cleared");
    assert_eq!(win.plays, plays + 1, "started again at the playhead");
    let from = win.played_from;
    assert!((1.0..=2.0).contains(&from), "from the playhead: {from}");
    assert!(!win.looped && win.loop_span().is_none(), "whole");
    drv.until(&mut win, 30, |w| w.marks.t > 2.5);
    assert_eq!(win.plays, plays + 1, "on past the old Out");
}

/// A selection made again while the whole playback Esc left goes on is not looped by it: at the
/// end it wraps to the start, not to the new In — only a playback started inside it loops it.
#[test]
fn pl_loop_a_selection_made_again_is_not_looped_by_the_playback_before() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "three.mkv", 3) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    win.marks = Marks {
        t: 1.2,
        in_s: Some(1.0),
        out_s: Some(2.0),
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    drv.until(&mut win, 30, |w| w.marks.t > 1.3);
    drv.key(&mut win, Key::Escape, Modifiers::NONE);
    // The same selection again, as I and O make it.
    (win.marks.in_s, win.marks.out_s) = (Some(1.0), Some(2.0));
    let plays = win.plays;
    drv.until(&mut win, 30, |w| w.plays == plays + 1);
    assert_eq!(
        (win.played_from, win.looped),
        (0.0, false),
        "the whole's wrap"
    );
}

/// Delete while a playback loops the selection (17 §5): the edit starts the playback again at
/// the playhead through `play()`, which drops the loop there — once: it is not started again a
/// pass later for the selection gone.
#[test]
fn pl_loop_delete_while_it_loops_starts_it_again_once() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "eight.mkv", 8) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    win.marks = Marks {
        t: 1.2,
        in_s: Some(1.0),
        out_s: Some(2.0),
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    drv.until(&mut win, 30, |w| w.marks.t > 1.3);
    // (The loop may have come round meanwhile: counted from here.)
    let plays = win.plays;
    drv.key(&mut win, Key::Delete, Modifiers::NONE);
    assert!(
        win.unsaved() && !win.marks.selected(),
        "the selection removed"
    );
    assert_eq!(
        (win.plays, win.looped),
        (plays + 1, false),
        "started again, whole"
    );
    drv.idle(&mut win, 3);
    assert_eq!(win.plays, plays + 1, "once");
}

/// A selection shorter than half a second is not looped (17 §5, [`SHORTEST_LOOP`]): a playback
/// started inside one plays on past its Out, as one started outside does; half a second loops.
#[test]
fn pl_loop_a_selection_shorter_than_half_a_second_plays_on() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "eight.mkv", 8) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    win.marks = Marks {
        t: 1.1,
        in_s: Some(1.0),
        out_s: Some(1.4),
    };
    assert!(!win.loops_at(1.1), "0.4 s");
    win.marks.out_s = Some(1.5);
    assert!(win.loops_at(1.1), "0.5 s");
    win.marks.out_s = Some(1.4);
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    assert!(!win.looped);
    drv.until(&mut win, 30, |w| w.marks.t > 1.8);
    assert_eq!(win.plays, 1, "on past Out");
}

/// The whole file's own wrap to 0 lands inside a selection that starts at 0 and stays whole: the
/// playback it starts loops no selection (its pieces are the whole timeline's).
#[test]
fn pl_loop_the_wrap_to_0_of_a_whole_playback_stays_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "two.mkv", 2) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    win.marks = Marks {
        t: 1.5,
        in_s: Some(0.0),
        out_s: Some(1.0),
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    drv.until(&mut win, 30, |w| w.plays >= 2);
    assert_eq!((win.played_from, win.looped), (0.0, false));
    assert_eq!(win.loop_span(), None, "the whole timeline");
}

/// The A-B loop on a sound (17 §5: "window, terminal, sound"): a sound loops once `Shift+L`
/// turns the loop on, and then a playback started inside the selection loops it from In.
#[test]
fn pl_loop_a_sound_loops_its_selection_with_the_loop_on() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(tools) = fixtures::tools() else {
        return;
    };
    let path = tmp.path().join("eight.wav");
    fixtures::tone(&tools, &path, 8);
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    assert!(!win.looping, "a sound alone does not loop");
    win.marks = Marks {
        t: 1.2,
        in_s: Some(1.0),
        out_s: Some(2.0),
    };
    drv.key(&mut win, Key::L, Modifiers::SHIFT);
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    assert!(win.looped);
    drv.until(&mut win, 30, |w| w.plays >= 2);
    assert_eq!(win.played_from, 1.0, "from In again");
}

/// `secs` s (at most 12) of 160 × 90 at 10 fps whose frame `n` is grey `n`, with a tone: long
/// enough for resume's 5 s guards at both ends.
pub(super) fn long(dir: &Path, name: &str, secs: u32) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join(name);
    let picture = format!("color=black:s=160x90:r=10:d={secs},format=rgb24,geq=r='N':g='N':b='N'");
    let tone = format!("sine=frequency=440:sample_rate=48000:duration={secs}");
    let args = [
        "-f",
        "lavfi",
        "-i",
        &picture,
        "-f",
        "lavfi",
        "-i",
        &tone,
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

/// [`window`] whose place is kept in `state` (17 §5's resume), told before its first pass.
fn resuming(path: &Path, dir: &Path, state: &Path) -> (MediaWindow, Driver) {
    let media = Media::probe(path).unwrap();
    let abs = path.to_str().unwrap().to_string();
    let mut fs = LocalFs::new();
    let at = fs.stat(&abs).unwrap();
    let origin = Origin::new(Box::new(fs), None, None, abs, at);
    let file = MediaFile::new(origin, &dir.join("cache"));
    let mut win = MediaWindow::new(
        media,
        file,
        dir.join("work"),
        Marks::default(),
        Selection::default(),
        Vec::new(),
    );
    win.sink = Sink::Null;
    win.volume = Box::leak(Box::new(AtomicU32::new(100)));
    win.resume_dir = Some(state.to_path_buf());
    let mut drv = Driver::new(900.0, 600.0);
    settle(&mut drv, &mut win);
    drv.until(&mut win, 30, |w| w.opened_at.is_some() && w.frame_ready());
    (win, drv)
}

/// The places kept in `state`, as written.
fn kept_places(state: &Path) -> String {
    std::fs::read_to_string(state.join(resume::FILE)).unwrap_or_default()
}

/// 17 §5's resume: the place is written when the window closes and read when the file opens
/// again — the paused frame there, `resumed at 0:06 · Home: from the start` on the status row;
/// Home and a close then forget it (within 5 s of the start), and so does a close within 5 s of
/// the end; the state file is in the state folder and nowhere else.
#[test]
fn pl_resume_a_file_opened_again_starts_where_it_was_left() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = long(tmp.path(), "twelve.mkv", 12) else {
        return;
    };
    let state = tmp.path().join("state");
    let (mut win, mut drv) = resuming(&path, tmp.path(), &state);
    assert_eq!((win.marks.t, win.status.text.as_str()), (0.0, ""));
    for _ in 0..6 {
        drv.key(&mut win, Key::ArrowRight, Modifiers::NONE);
    }
    assert_eq!(win.marks.t, 6.0);
    assert_eq!(kept_places(&state), "", "not every pass: on close");
    drop(win);
    let kept = kept_places(&state);
    assert!(
        kept.contains(path.to_str().unwrap()) && kept.contains("\"at\":6.0"),
        "{kept}"
    );
    let mut files: Vec<String> = (std::fs::read_dir(&state).unwrap())
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    files.sort();
    assert_eq!(
        files,
        [resume::FILE, resume::LOCK],
        "the state file and its lock alone"
    );
    let (win, _drv) = resuming(&path, tmp.path(), &state);
    assert_eq!(win.marks.t, 6.0, "where it was left");
    assert_eq!(win.status.text, "resumed at 0:06 · Home: from the start");
    assert_eq!(index_of(&win.shown_rgba), 60, "the paused frame there");
    assert!(win.player.is_none() && win.plays == 0, "paused");
    // Closed where it opened: nothing new to keep.
    drop(win);
    assert!(kept_places(&state).contains("\"at\":6.0"));
    // Home, then a close: from the start next time.
    let (mut win, mut drv) = resuming(&path, tmp.path(), &state);
    drv.key(&mut win, Key::Home, Modifiers::NONE);
    drop(win);
    assert!(!kept_places(&state).contains("twelve"), "forgotten");
    let (mut win, mut drv) = resuming(&path, tmp.path(), &state);
    assert_eq!((win.marks.t, win.status.text.as_str()), (0.0, ""));
    // Within 5 s of the end: forgotten too — 6 s kept, then 7 s of 12.
    for _ in 0..6 {
        drv.key(&mut win, Key::ArrowRight, Modifiers::NONE);
    }
    drop(win);
    assert!(kept_places(&state).contains("\"at\":6.0"));
    let (mut win, mut drv) = resuming(&path, tmp.path(), &state);
    drv.key(&mut win, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(win.marks.t, 7.0);
    drop(win);
    assert!(
        !kept_places(&state).contains("twelve"),
        "7 s of 12: within 5 s of the end"
    );
}

/// A place kept for `path` at `at` s, as a close would have written it.
fn keep_at(path: &Path, state: &Path, at: f64) {
    let stat = std::fs::metadata(path).unwrap();
    let key = resume::Key {
        host: crate::cache::LOCAL_HOST.to_string(),
        path: path.to_str().unwrap().to_string(),
        size: stat.len(),
        mtime: stat.modified().unwrap(),
    };
    resume::write(state, &key, Some(at), std::time::SystemTime::now()).unwrap();
}

/// An earlier session's recovery rows ask first (17 §5): with a journal of the file left by a
/// session killed mid-edit, the window opens at the start — not where it was left — the rows up.
#[test]
fn pl_resume_the_recovery_rows_ask_first() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = long(tmp.path(), "twelve.mkv", 12) else {
        return;
    };
    let state = tmp.path().join("state");
    // An earlier session: a piece deleted (an edit, kept in its journal), then a kill.
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    (win.marks.in_s, win.marks.out_s) = (Some(1.0), Some(2.0));
    drv.key(&mut win, Key::Delete, Modifiers::NONE);
    assert!(win.unsaved(), "an edit");
    drv.until(&mut win, 30, |w| w.schedule.status() == journal::Keep::Kept);
    win.crash();
    keep_at(&path, &state, 6.0);
    let (win, _drv) = resuming(&path, tmp.path(), &state);
    assert!(!win.rows.is_empty(), "the earlier session's row");
    assert_eq!(win.marks.t, 0.0, "not resumed over the rows");
    assert!(!win.status.text.contains("resumed"), "{}", win.status.text);
}

/// Keyed by size and modification time (17 §5): the same file changed since (here its time)
/// does not resume; a file shown at a revision neither resumes nor keeps a place; nor does a
/// scripted run keep one (its playhead is its state's).
#[test]
fn pl_resume_not_for_a_changed_file_a_revision_or_a_script() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = long(tmp.path(), "twelve.mkv", 12) else {
        return;
    };
    let state = tmp.path().join("state");
    keep_at(&path, &state, 6.0);
    let (win, _drv) = resuming(&path, tmp.path(), &state);
    assert_eq!(win.marks.t, 6.0, "kept for the file as it is");
    drop(win);
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    let later = std::fs::metadata(&path).unwrap().modified().unwrap() + Duration::from_secs(60);
    file.set_modified(later).unwrap();
    drop(file);
    let (win, _drv) = resuming(&path, tmp.path(), &state);
    assert_eq!(
        (win.marks.t, win.status.text.as_str()),
        (0.0, ""),
        "changed"
    );
    drop(win);
    // At a revision: told before its first pass, as the browser tells it.
    keep_at(&path, &state, 6.0);
    let before = kept_places(&state);
    let media = Media::probe(&path).unwrap();
    let abs = path.to_str().unwrap().to_string();
    let at = LocalFs::new().stat(&abs).unwrap();
    let origin = Origin::new(Box::new(LocalFs::new()), None, None, abs, at);
    let mut win = MediaWindow::new(
        media,
        MediaFile::new(origin, &tmp.path().join("cache")),
        tmp.path().join("work"),
        Marks::default(),
        Selection::default(),
        Vec::new(),
    );
    (win.sink, win.resume_dir) = (Sink::Null, Some(state.clone()));
    crate::gui::Window::set_read_only(&mut win, true);
    let mut drv = Driver::new(900.0, 600.0);
    drv.until(&mut win, 30, |w| w.opened_at.is_some() && w.frame_ready());
    assert_eq!(win.marks.t, 0.0, "a revision does not resume");
    drv.key(&mut win, Key::ArrowRight, Modifiers::NONE);
    drop(win);
    assert_eq!(kept_places(&state), before, "nor keeps a place");
    // A scripted run.
    let (mut win, mut drv) = resuming(&path, tmp.path(), &state);
    win.scripted = true;
    drv.key(&mut win, Key::ArrowRight, Modifiers::NONE);
    drop(win);
    assert_eq!(kept_places(&state), before, "a script keeps none");
}

/// `<` / `>` typed (17 §3 rule 5, A9's way): as the window sends them (the key with Shift, and
/// its text), as a terminal or an input method gives them (the text alone, a commit) — each
/// asks its host for the folder's previous / next file, once; on a remote screen too, where
/// nothing starts playing; `,` and `.` alone are not steps.
#[test]
fn pl_step_the_typed_keys_ask_the_host() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed(tmp.path(), "two.mkv", 2) else {
        return;
    };
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
    let shift_period = |pressed| Event::Key {
        key: Key::Period,
        physical_key: Some(Key::Period),
        pressed,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    };
    drv.frame(
        &mut win,
        vec![shift_period(true), Event::Text(">".into())],
        Modifiers::SHIFT,
    );
    drv.frame(&mut win, vec![shift_period(false)], Modifiers::NONE);
    assert_eq!(crate::gui::Window::take_step(&mut win), Some(1));
    assert_eq!(crate::gui::Window::take_step(&mut win), None, "taken once");
    drv.frame(&mut win, vec![Event::Text("<".into())], Modifiers::NONE);
    assert_eq!(crate::gui::Window::take_step(&mut win), Some(-1));
    let commit = Event::Ime(egui::ImeEvent::Commit(">".into()));
    drv.frame(&mut win, vec![commit], Modifiers::NONE);
    assert_eq!(crate::gui::Window::take_step(&mut win), Some(1));
    drv.frame(&mut win, vec![Event::Text(",.".into())], Modifiers::NONE);
    assert_eq!(crate::gui::Window::take_step(&mut win), None);
    assert!(crate::gui::Window::steps_media(&win));
    // What the next one keeps: the speed and the mute; full screen a video's.
    drv.frame(&mut win, vec![Event::Text("}".into())], Modifiers::NONE);
    drv.key(&mut win, Key::M, Modifiers::SHIFT);
    drv.key(&mut win, Key::F, Modifiers::NONE);
    let kept = crate::gui::Window::kept(&win);
    let played = crate::gui::Played {
        speed: 2.0,
        muted: true,
    };
    assert_eq!((kept.full, kept.played), (true, Some(played)));
    assert_eq!(win.plays, 0, "nothing played");
}

/// M40-esc: F1's Esc line in the media window of its own says its last Esc — the file browser
/// on its folder — after what Esc does first; hosted, the browser's help says its Esc.
#[test]
fn the_help_says_the_last_esc_opens_the_folder() {
    let esc = |video: bool, one: bool| {
        (key_lines(video, one).into_iter())
            .find(|(k, _)| k == "Esc")
            .map(|(_, w)| w)
    };
    for video in [true, false] {
        let said = esc(video, true).expect("the Esc line");
        assert!(
            said.starts_with("Leave full screen; else stop the export"),
            "{said}"
        );
        assert!(
            said.ends_with("else the file browser on its folder, the bar on this file"),
            "{said}"
        );
        assert_eq!(esc(video, false), None, "hosted");
    }
}

/// F1's lines (17 §7 A8, one text in both backends): `< · >` and dropping a file — said to be
/// the window's and not Wayland's — and Shift+L's names the selection's loop.
#[test]
fn pl_loop_list_the_help_names_its_keys() {
    for video in [true, false] {
        let lines = key_lines(video, true);
        let words = |key: &str| {
            (lines.iter())
                .find(|(k, _)| k == key)
                .map(|(_, w)| w.clone())
                .unwrap_or_else(|| panic!("no {key} line: {lines:#?}"))
        };
        assert_eq!(
            words("< · >"),
            "The folder's video or sound before, after (typed; the list's order)"
        );
        let drop = words("Drop a file");
        assert!(drop.ends_with("(in the window; not on Wayland)"), "{drop}");
        assert!(words("Shift+L").contains("the selection loops"));
    }
}
