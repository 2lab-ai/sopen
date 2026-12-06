//! PL-transport (17 §5): the volume (↑ / ↓), mute (Shift+M — `M` exact for Mono → Stereo), the
//! chapters (PgUp / PgDn), Home / End and the speed (`[ ] { } \`, typed) in the media window,
//! driven by real input events through its `ui`; what reaches the output is recorded
//! (`Sink::Recording`), never a device. Needs ffmpeg. No test bounds how late a frame or a
//! sample is: they wait (with a ceiling for a hang) and check what came, and when.

use super::*;
use crate::gui::playback::Recorder;
use crate::gui::testkit::{command, Driver};
use crate::remote::{LocalFs, RemoteFs};
use eframe::egui::{Event, Key, Modifiers};

struct Fx {
    _tmp: tempfile::TempDir,
    win: MediaWindow,
    drv: Driver,
}

/// A volume store of a test's own (17 §5 keeps the volume for the run: tests run at once).
fn own_volume() -> &'static AtomicU32 {
    Box::leak(Box::new(AtomicU32::new(100)))
}

/// The window on `path`, as `open` makes it, its sound to `sink`, the volume kept in `volume`.
fn open_with(tmp: tempfile::TempDir, path: &Path, sink: Sink, volume: &'static AtomicU32) -> Fx {
    let media = Media::probe(path).unwrap();
    let abs = path.to_str().unwrap().to_string();
    let mut fs = LocalFs::new();
    let at = fs.stat(&abs).unwrap();
    let origin = Origin::new(Box::new(fs), None, None, abs, at);
    let file = MediaFile::new(origin, &tmp.path().join("cache"));
    let mut win = MediaWindow::new(
        media,
        file,
        tmp.path().join("work"),
        Marks::default(),
        Selection::default(),
        Vec::new(),
    );
    assert!(
        std::ptr::eq(win.volume, &VOLUME),
        "a window keeps the run's volume"
    );
    win.sink = sink;
    win.volume = volume;
    let mut fx = Fx {
        _tmp: tmp,
        win,
        drv: Driver::new(900.0, 600.0),
    };
    fx.settle();
    fx
}

fn open(tmp: tempfile::TempDir, path: &Path) -> Fx {
    open_with(tmp, path, Sink::Null, own_volume())
}

impl Fx {
    /// Passes until the waveform or the frame at the playhead is on screen.
    fn settle(&mut self) {
        self.drv.until(&mut self.win, 30, |w| {
            w.timeline_rect.is_some()
                && if w.audio_only() {
                    w.painted
                } else {
                    w.frame_ready()
                }
        });
    }

    fn key(&mut self, key: Key, mods: Modifiers) {
        self.drv.key(&mut self.win, key, mods);
    }

    /// `c` typed as the window sends it (egui-winit 0.37): its key, with the modifiers it
    /// takes, and its text in one pass; the release in the next.
    fn typed(&mut self, key: Key, mods: Modifiers, c: char) {
        let event = |pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: mods,
        };
        let down = vec![event(true), Event::Text(c.to_string())];
        self.drv.frame(&mut self.win, down, mods);
        self.drv.frame(&mut self.win, vec![event(false)], mods);
        self.drv.idle(&mut self.win, 1);
    }

    /// `text` alone, as a terminal or an input method gives a character egui has no key for.
    fn text(&mut self, event: Event) {
        self.drv.frame(&mut self.win, vec![event], Modifiers::NONE);
        self.drv.idle(&mut self.win, 1);
    }

    fn status(&self) -> &str {
        &self.win.status.text
    }

    fn player(&self) -> Option<(f64, Option<f32>)> {
        (self.win.player.as_ref()).map(|p| (p.speed(), p.gain()))
    }
}

/// `secs` of a 440 Hz tone, mono, 44.1 kHz (a WAV; `sine`'s level, ⅛ — 3 dB under it once
/// played as two channels).
fn mono(dir: &Path, secs: u32) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("mono.wav");
    let tone = format!("sine=frequency=440:sample_rate=44100:duration={secs}");
    fixtures::make(&tools, &["-f", "lavfi", "-i", &tone], &path);
    Some(path)
}

/// 10 s of 160 × 90 at 30 fps, H.264, with a tone: no playback of a test reaches its end (and
/// loops, starting again), on a slow runner too.
fn video(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("clip.mp4");
    let args = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=160x90:rate=30:duration=10",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=10",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
    ];
    fixtures::make(&tools, &args, &path);
    Some(path)
}

/// 2 s of 160 × 90 at 30 fps whose frame `n` is grey `4n` (FFV1, lossless: the grey read back
/// is the index), with a sound that is a tone for its first second and silence for its second
/// (PCM): what plays at a speed is told apart by both.
fn indexed_tone_then_silence(dir: &Path) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join("indexed.mkv");
    let picture = "color=black:s=160x90:r=30:d=2,format=rgb24,geq=r='4*N':g='4*N':b='4*N'";
    let sound = "aevalsrc='if(lt(t,1),0.5*sin(2*PI*440*t),0)':s=48000:d=2";
    let args = [
        "-f",
        "lavfi",
        "-i",
        picture,
        "-f",
        "lavfi",
        "-i",
        sound,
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

/// The index an [`indexed_tone_then_silence`] frame's pixel carries.
fn index_of(rgba: &[u8]) -> i64 {
    (f64::from(rgba[0]) / 4.0).round() as i64
}

/// The largest |sample| of `samples`.
fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

/// The root mean square of `samples`.
fn rms(samples: &[f32]) -> f64 {
    let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    (sum / samples.len().max(1) as f64).sqrt()
}

/// What `rec` is given of the decoder's sound from the moment a few buffers after this call
/// (one being rendered while a gain changed is not taken) until `n` more samples came.
fn next_samples(fx: &mut Fx, rec: &'static Recorder, n: usize) -> Vec<f32> {
    let writes = rec.writes.load(SeqCst);
    fx.drv
        .until(&mut fx.win, 20, |_| rec.writes.load(SeqCst) >= writes + 3);
    let from = rec.written();
    fx.drv.until(&mut fx.win, 20, |_| rec.written() >= from + n);
    rec.since(from)
}

/// `Shift+M` mutes — the mixer's gain 0, what the output gets silent from then on, no restart —
/// and again un-mutes; `M` alone is Mono → Stereo (17 §5: `M` exact) — a behaviour change: on the
/// base Shift+M toggled Mono → Stereo, an edit. The mute is no edit.
#[test]
fn pl_transport_shift_m_mutes_and_m_alone_is_mono_to_stereo() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = mono(tmp.path(), 12) else {
        return;
    };
    let rec = Recorder::new();
    let mut fx = open_with(tmp, &path, Sink::Recording(rec), own_volume());
    fx.key(Key::M, Modifiers::SHIFT);
    assert!(
        !fx.win.timeline.stereo() && !fx.win.unsaved() && fx.win.as_opened(),
        "Shift+M is no edit"
    );
    assert_eq!(fx.status(), "muted");
    // Playing, muted from its first sample: the gain is given to the start.
    fx.key(Key::Space, Modifiers::NONE);
    assert_eq!(fx.player(), Some((1.0, Some(0.0))));
    assert_eq!(peak(&next_samples(&mut fx, rec, 9600)), 0.0, "silent");
    // Heard again, at once: no restart.
    fx.key(Key::M, Modifiers::SHIFT);
    assert_eq!(fx.status(), "volume 100 %");
    assert_eq!((fx.player(), fx.win.plays), (Some((1.0, Some(1.0))), 1));
    let heard = peak(&next_samples(&mut fx, rec, 9600));
    assert!(heard > 0.05, "heard: {heard}");
    fx.key(Key::M, Modifiers::SHIFT);
    assert_eq!((fx.player(), fx.win.plays), (Some((1.0, Some(0.0))), 1));
    assert_eq!(peak(&next_samples(&mut fx, rec, 9600)), 0.0, "muted again");
    // `M` alone: Mono → Stereo, an edit (one undo step); the mute stays.
    fx.key(Key::M, Modifiers::NONE);
    assert!(fx.win.timeline.stereo() && fx.win.unsaved(), "M alone");
    assert_eq!(fx.player().map(|p| p.1), Some(Some(0.0)), "still muted");
    // A held M — its press, then the auto-repeat's presses (egui marks them repeats: the key is
    // still down) — toggles it once.
    let press = |pressed| Event::Key {
        key: Key::M,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for _ in 0..3 {
        fx.drv
            .frame(&mut fx.win, vec![press(true)], Modifiers::NONE);
    }
    fx.drv
        .frame(&mut fx.win, vec![press(false)], Modifiers::NONE);
    assert!(!fx.win.timeline.stereo(), "held, it toggled once");
}

/// ↑ / ↓: the volume 5 % a press, 0–100 % (no boost), said on the status row and the info row,
/// heard at once at the mixer (no restart) — and kept for the run: a window opened after it
/// plays at it.
#[test]
fn pl_transport_up_and_down_are_the_runs_volume_heard_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = mono(tmp.path(), 12) else {
        return;
    };
    let (rec, volume) = (Recorder::new(), own_volume());
    let copy = tmp.path().join("again.wav");
    std::fs::copy(&path, &copy).unwrap();
    let mut fx = open_with(tmp, &path, Sink::Recording(rec), volume);
    fx.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(fx.status(), "volume 100 %", "no boost");
    fx.key(Key::Space, Modifiers::NONE);
    let full = peak(&next_samples(&mut fx, rec, 9600));
    assert!(full > 0.05, "{full}");
    for _ in 0..10 {
        fx.key(Key::ArrowDown, Modifiers::NONE);
    }
    assert_eq!(fx.status(), "volume 50 %");
    assert_eq!(fx.player(), Some((1.0, Some(0.5))));
    assert_eq!(fx.win.plays, 1, "no restart");
    let half = peak(&next_samples(&mut fx, rec, 9600));
    assert!(
        (half - full / 2.0).abs() < 0.01,
        "half as loud: {half} of {full}"
    );
    fx.win.status = Status::default();
    fx.drv.idle(&mut fx.win, 1);
    assert!(fx.drv.find_text("volume 50 %").is_some(), "the info row");
    // Held: each repeat is a step; down to 0, never below.
    let held = |repeat| Event::Key {
        key: Key::ArrowDown,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    let events = std::iter::once(held(false))
        .chain(std::iter::repeat_with(|| held(true)).take(11))
        .collect();
    fx.drv.frame(&mut fx.win, events, Modifiers::NONE);
    assert_eq!(fx.status(), "volume 0 %");
    assert_eq!(fx.player(), Some((1.0, Some(0.0))));
    for _ in 0..4 {
        fx.key(Key::ArrowUp, Modifiers::NONE);
    }
    // Not with another modifier (Shift+↑ is a terminal's scrollback, 17 §3 rule 5).
    fx.key(Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(fx.status(), "volume 20 %");
    // Muted, a step says so; the volume is not an edit either.
    fx.key(Key::M, Modifiers::SHIFT);
    fx.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(fx.status(), "volume 25 % — muted");
    assert!(fx.win.as_opened());
    // The run's: the next window plays at 25 % (not muted: that is a window's).
    let mut next = open_with(tempfile::tempdir().unwrap(), &copy, Sink::Null, volume);
    next.key(Key::Space, Modifiers::NONE);
    assert_eq!(next.player(), Some((1.0, Some(0.25))));
    next.drv.idle(&mut next.win, 1);
    assert!(next.drv.find_text("volume 25 %").is_some());
}

/// Home and End: the first and the last frame. Playing, Home plays on from the start; End stops
/// there, the last frame on screen (played from it, the clip would end — and loop — at once).
#[test]
fn pl_transport_home_and_end_are_the_first_and_the_last_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = video(tmp.path()) else {
        return;
    };
    let mut fx = open(tmp, &path);
    let last = fx.win.timeline.secs(fx.win.timeline.len() - 1);
    fx.key(Key::End, Modifiers::NONE);
    assert_eq!(fx.win.marks.t, last);
    fx.drv.until(&mut fx.win, 20, |w| w.frame_ready());
    assert_eq!(fx.win.tex_at, Some((last, Some(fx.win.frame_at(last)))));
    fx.key(Key::Home, Modifiers::NONE);
    assert_eq!(fx.win.marks.t, 0.0);
    // Playing.
    fx.key(Key::Space, Modifiers::NONE);
    fx.drv.until(&mut fx.win, 20, |w| w.marks.t > 0.5);
    fx.key(Key::Home, Modifiers::NONE);
    assert!(fx.win.player.is_some(), "plays on");
    assert_eq!((fx.win.played_from, fx.win.plays), (0.0, 2));
    fx.drv.until(&mut fx.win, 20, |w| w.marks.t > 0.5);
    fx.key(Key::End, Modifiers::NONE);
    assert!(fx.win.player.is_none(), "stopped at the end");
    assert_eq!(fx.win.marks.t, last);
    fx.drv.until(&mut fx.win, 20, |w| w.frame_ready());
    assert_eq!(fx.win.tex_at, Some((last, Some(fx.win.frame_at(last)))));
    // Not with a modifier.
    fx.key(Key::Home, Modifiers::SHIFT);
    assert_eq!(fx.win.marks.t, last);
}

/// The speed's keys (17 §5), typed as the window sends them: `[` `]` ×0.9 / ×1.1, `{` `}` ×0.5 /
/// ×2 (with Shift), `\` back to 1×, 0.25×–4×, said `speed 1.5×`; none is an edit. While playing,
/// each starts the playback again at the playhead through `play()` (17 §3 rule 3) at the new
/// speed — said after the restart, which clears the row — and one that leaves the speed as it is
/// (`}` at 4×, `\` at 1×) only says it.
#[test]
fn pl_transport_the_speed_keys_and_a_restart_at_the_playhead() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = video(tmp.path()) else {
        return;
    };
    let mut fx = open(tmp, &path);
    let shift = Modifiers::SHIFT;
    let cases = [
        (Key::CloseCurlyBracket, shift, '}', 2.0, "speed 2×"),
        (Key::CloseCurlyBracket, shift, '}', 4.0, "speed 4×"),
        (Key::CloseCurlyBracket, shift, '}', 4.0, "speed 4×"),
        (Key::Backslash, Modifiers::NONE, '\\', 1.0, "speed 1×"),
        (Key::OpenBracket, Modifiers::NONE, '[', 0.9, "speed 0.9×"),
        (Key::CloseBracket, Modifiers::NONE, ']', 0.99, "speed 0.99×"),
        (Key::OpenCurlyBracket, shift, '{', 0.495, "speed 0.5×"),
        (Key::OpenCurlyBracket, shift, '{', 0.25, "speed 0.25×"),
        (Key::OpenCurlyBracket, shift, '{', 0.25, "speed 0.25×"),
        (
            Key::CloseBracket,
            Modifiers::NONE,
            ']',
            0.275,
            "speed 0.28×",
        ),
    ];
    for (key, mods, c, speed, said) in cases {
        fx.typed(key, mods, c);
        assert!((fx.win.speed - speed).abs() < 1e-9, "{c}: {}", fx.win.speed);
        assert_eq!(fx.status(), said);
    }
    assert!(fx.win.as_opened() && !fx.win.has_edits(), "no edit");
    fx.typed(Key::Backslash, Modifiers::NONE, '\\');
    // Playing: a restart at the playhead, at the new speed.
    fx.key(Key::Space, Modifiers::NONE);
    fx.drv.until(&mut fx.win, 20, |w| w.marks.t > 0.5);
    assert_eq!(fx.player(), Some((1.0, Some(1.0))));
    fx.typed(Key::CloseCurlyBracket, shift, '}');
    // From the playhead's frame (`play()` starts on the frame nearest it: past 0.5 s, 0.5 s or
    // later).
    let from = fx.win.played_from;
    assert!(from >= 0.5, "from the playhead: {from}");
    assert_eq!(fx.win.plays, 2, "started again");
    assert_eq!(fx.player().map(|p| p.0), Some(2.0));
    assert_eq!(fx.status(), "speed 2×", "said after the restart");
    fx.win.status = Status::default();
    fx.drv.idle(&mut fx.win, 1);
    assert!(fx.drv.find_text("speed 2×").is_some(), "the info row");
    // A key that leaves the speed as it is — `}` at 4×, `\` at 1× — says it and starts nothing
    // again (no gap in the sound).
    fx.typed(Key::CloseCurlyBracket, shift, '}');
    assert_eq!((fx.win.plays, fx.player().map(|p| p.0)), (3, Some(4.0)));
    fx.win.status = Status::default();
    fx.typed(Key::CloseCurlyBracket, shift, '}');
    assert_eq!(fx.status(), "speed 4×");
    assert_eq!(
        (fx.win.plays, fx.player().map(|p| p.0)),
        (3, Some(4.0)),
        "no restart"
    );
    fx.typed(Key::Backslash, Modifiers::NONE, '\\');
    assert_eq!((fx.win.plays, fx.player().map(|p| p.0)), (4, Some(1.0)));
    fx.typed(Key::Backslash, Modifiers::NONE, '\\');
    assert_eq!((fx.status(), fx.win.plays), ("speed 1×", 4), "no restart");
}

/// 17 §7 A9: `{` as the window sends it (its key with Shift, and its text) and as a terminal or
/// an input method gives it (the text alone, no Shift) both halve the speed; `₩` — a Korean
/// layout's `\`, text alone — and `\` give 1× again; a `{` inside other text still counts, the
/// rest of the text left as it was.
#[test]
fn pl_transport_a9_a_curly_bracket_typed_either_way_halves_the_speed() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = video(tmp.path()) else {
        return;
    };
    let mut fx = open(tmp, &path);
    fx.typed(Key::OpenCurlyBracket, Modifiers::SHIFT, '{');
    assert_eq!(fx.status(), "speed 0.5×", "as the window sends it");
    fx.text(Event::Text("{".into()));
    assert_eq!(fx.status(), "speed 0.25×", "the text alone");
    fx.text(Event::Text("₩".into()));
    assert_eq!(fx.status(), "speed 1×", "₩");
    fx.text(Event::Ime(egui::ImeEvent::Commit("}".into())));
    assert_eq!(fx.status(), "speed 2×", "an input method's commit");
    fx.text(Event::Text("\\".into()));
    assert_eq!(fx.status(), "speed 1×");
    // With Cmd/Ctrl, egui-winit and the terminal send no text: not the speed.
    fx.key(Key::OpenCurlyBracket, command(true));
    assert_eq!(fx.win.speed, 1.0);
}

/// 17 §7 A4: the chapters through an edit that removes the piece holding one, on a file whose
/// start is not 0 (its timestamps and chapters from 2 s on): each chapter at its source time —
/// ffprobe's less the file's start — mapped through the pieces; the one removed is not listed
/// (and not counted); PgDn / PgUp go between them, named `chapter 2/2 — Three` — playing too,
/// said after the restart; past the last, as End; before the first, the start.
#[test]
fn pl_transport_a4_chapters_through_an_edit_on_a_file_that_starts_late() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = fixtures::chaptered(tmp.path()) else {
        return;
    };
    let mut fx = open(tmp, &path);
    let probe = &fx.win.media.probe;
    let starts: Vec<Option<f64>> = probe.chapters.iter().map(|c| c.start).collect();
    assert_eq!(
        starts,
        [Some(0.0), Some(1.0), Some(2.5)],
        "from the file's start"
    );
    // Unedited: all three, at their own times.
    let at = |fx: &Fx| -> Vec<(Tick, Option<String>)> { fx.win.chapters() };
    let names = |v: &[&str]| v.iter().map(|s| Some(s.to_string())).collect::<Vec<_>>();
    assert_eq!(
        at(&fx),
        [0, 30, 75]
            .into_iter()
            .zip(names(&["One", "Two", "Three"]))
            .collect::<Vec<_>>()
    );
    // 0.9 s – 1.5 s removed: Two (at 1.0 s) goes, Three moves 0.6 s earlier.
    let ctx = fx.drv.ctx.clone();
    let view = fx.win.view();
    assert!(fx.win.timeline.cut(27, 45, view).is_some());
    fx.win.edited(&ctx);
    fx.settle();
    assert_eq!(
        at(&fx),
        [
            (0, Some("One".to_string())),
            (57, Some("Three".to_string()))
        ]
    );
    fx.key(Key::PageDown, Modifiers::NONE);
    assert_eq!(fx.status(), "chapter 2/2 — Three");
    assert_eq!(fx.win.marks.t, 57.0 / 30.0);
    fx.drv.until(&mut fx.win, 20, |w| w.frame_ready());
    let shown = (f64::from(fx.win.shown_rgba[0]) / 2.0).round() as i64;
    assert_eq!(shown, 75, "Three's own frame (source 2.5 s) on screen");
    // Past the last: End — the last frame, stopped.
    fx.key(Key::PageDown, Modifiers::NONE);
    let last = fx.win.timeline.secs(fx.win.timeline.len() - 1);
    assert_eq!((fx.win.marks.t, fx.win.player.is_none()), (last, true));
    // PgUp: back to the start of the chapter the playhead is in — more than 5 s into it — then,
    // within 5 s of a start, the chapter before; before the first, the start.
    let (length, three) = (fx.win.length(), 57.0 / 30.0);
    let back = if last - three > CHAPTER_BACK {
        "Three"
    } else {
        "One"
    };
    fx.key(Key::PageUp, Modifiers::NONE);
    assert!(fx.status().ends_with(back), "{} at {length}", fx.status());
    fx.win.marks.t = three + 0.5;
    fx.key(Key::PageUp, Modifiers::NONE);
    assert_eq!(fx.status(), "chapter 1/2 — One");
    assert_eq!(fx.win.marks.t, 0.0);
    fx.win.status = Status::default();
    fx.key(Key::PageUp, Modifiers::NONE);
    assert_eq!((fx.status(), fx.win.marks.t), ("chapter 1/2 — One", 0.0));
    // Playing: PgDn starts the playback again there, the row says it after.
    fx.key(Key::Space, Modifiers::NONE);
    fx.key(Key::PageDown, Modifiers::NONE);
    assert_eq!(fx.status(), "chapter 2/2 — Three");
    assert!(fx.win.player.is_some(), "plays on");
    assert_eq!(fx.win.played_from, three);
    // Not with a modifier (Shift+PgDn is a terminal's scrollback, 17 §3 rule 5).
    fx.key(Key::Space, Modifiers::NONE);
    let t = fx.win.marks.t;
    fx.key(Key::PageUp, Modifiers::SHIFT);
    assert_eq!(fx.win.marks.t, t);
}

/// A sound whose file starts after 0 — an MP3's encoder delay, 0.025 s — keeps a chapter that
/// starts before its first sample: it starts at it, tick 0 (17 §3 rule 2; an audiobook's or a
/// podcast's first ID3 chapter). Both are listed — One at 0, Two 0.025 s before 2 s — PgDn from
/// the start names `chapter 2/2 — Two`, PgUp back `chapter 1/2 — One`. Of chapters that all start
/// before the first sample, the one that starts last is the one at 0: it is the one playing there.
#[test]
fn pl_transport_a_chapter_before_a_sounds_first_sample_starts_at_it() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = fixtures::chaptered_mp3(tmp.path()) else {
        return;
    };
    let mut fx = open(tmp, &path);
    let one = fx.win.media.probe.chapters[0].start.unwrap();
    assert!(one < 0.0, "One starts before the first sample: {one}");
    let titles = |fx: &Fx| -> Vec<Option<String>> {
        fx.win.chapters().into_iter().map(|(_, t)| t).collect()
    };
    let named = |v: &[&str]| v.iter().map(|s| Some(s.to_string())).collect::<Vec<_>>();
    assert_eq!(titles(&fx), named(&["One", "Two"]));
    let list = fx.win.chapters();
    assert_eq!(list[0].0, 0, "One at the first sample");
    let two = fx.win.timeline.secs(list[1].0);
    assert!((two - (2.0 + one)).abs() < 1e-4, "Two at {two}");
    fx.key(Key::PageDown, Modifiers::NONE);
    assert_eq!((fx.status(), fx.win.marks.t), ("chapter 2/2 — Two", two));
    fx.key(Key::PageUp, Modifiers::NONE);
    assert_eq!((fx.status(), fx.win.marks.t), ("chapter 1/2 — One", 0.0));
    let before = crate::ffmpeg::Chapter {
        start: Some(-5.0),
        title: Some("Before".to_string()),
    };
    Arc::make_mut(&mut fx.win.media)
        .probe
        .chapters
        .insert(0, before);
    assert_eq!(
        titles(&fx),
        named(&["One", "Two"]),
        "the one that starts last"
    );
}

/// A file without chapters: PgDn is 60 s on — past the end, as End: the last frame, playback
/// stopped there, as past a file's last chapter — and PgUp 60 s back (here, to the start; playing,
/// on from there).
#[test]
fn pl_transport_without_chapters_page_keys_step_a_minute() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = video(tmp.path()) else {
        return;
    };
    let mut fx = open(tmp, &path);
    let last = fx.win.timeline.secs(fx.win.timeline.len() - 1);
    fx.key(Key::PageDown, Modifiers::NONE);
    assert_eq!(fx.win.marks.t, last);
    fx.key(Key::PageUp, Modifiers::NONE);
    assert_eq!(fx.win.marks.t, 0.0);
    fx.key(Key::Space, Modifiers::NONE);
    fx.drv.until(&mut fx.win, 20, |w| w.marks.t > 0.3);
    fx.key(Key::PageUp, Modifiers::NONE);
    assert!(
        fx.win.player.is_some() && fx.win.played_from == 0.0,
        "on from the start"
    );
    fx.key(Key::PageDown, Modifiers::NONE);
    assert!(fx.win.player.is_none(), "stopped at the end");
    assert_eq!(fx.win.marks.t, last);
}

/// At 2× (17 §5), the loop off: a 2 s clip's playback ends with 1 s of sound handed to the
/// output — its first half the tone (the clip's first second, `atempo`'d), the rest the
/// silence (its second) — the playhead at its end; each frame shown is the one of its time
/// (its index its time × 30: the picture's times scaled too, so picture and sound stay
/// together) and due by the drop rule (pts ≤ the clock + half a frame of timeline time). A
/// wait to the end, no bound on how late anything is.
#[test]
fn pl_transport_at_2x_a_2_s_clip_ends_after_1_s_of_sound_picture_with_it() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = indexed_tone_then_silence(tmp.path()) else {
        return;
    };
    let rec = Recorder::new();
    let mut fx = open_with(tmp, &path, Sink::Recording(rec), own_volume());
    fx.key(Key::L, Modifiers::SHIFT);
    assert!(!fx.win.looping);
    fx.typed(Key::CloseCurlyBracket, Modifiers::SHIFT, '}');
    fx.key(Key::Space, Modifiers::NONE);
    assert_eq!(fx.player().map(|p| p.0), Some(2.0));
    let mut frames = 0;
    let deadline = Instant::now() + crate::gui::testkit::HANG;
    while fx.win.player.is_some() {
        assert!(Instant::now() < deadline, "never ended");
        fx.drv.idle(&mut fx.win, 1);
        if let (Some((pts, None)), Some(_)) = (fx.win.tex_at, &fx.win.player) {
            assert_eq!(
                index_of(&fx.win.shown_rgba),
                (pts * 30.0).round() as i64,
                "the frame of {pts}"
            );
            assert!(
                pts <= fx.win.marks.t + 0.5 * 2.0 / 30.0 + 1e-9,
                "due: {pts} at {}",
                fx.win.marks.t
            );
            frames += 1;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(frames > 0, "frames were shown");
    let end = fx.win.length();
    assert!(
        fx.win.marks.t > end - 0.1,
        "at its end: {} of {end}",
        fx.win.marks.t
    );
    let sound = rec.since(0);
    let played = sound.len() as f64 / 2.0 / 48_000.0;
    assert!(
        (played - 1.0).abs() < 0.05,
        "1 s of sound for 2 s of clip: {played}"
    );
    let window = |from: f64, to: f64| {
        let at = |s: f64| ((s * 48_000.0) as usize * 2).min(sound.len());
        rms(&sound[at(from)..at(to)])
    };
    let (tone, silence) = (window(0.05, 0.45), window(0.55, 0.95));
    assert!(
        tone > 0.2 && silence < 0.02,
        "the tone then the silence: {tone} {silence}"
    );
}

/// 17 §3 rule 1: the speed, the volume and the mute change what plays, never the file — a Save
/// after them writes exactly the bytes a Save of the same edit writes without them, and they are
/// no edit (nothing asks on close, nothing kept).
#[test]
fn pl_transport_save_writes_the_same_bytes_whatever_the_player_keys_did() {
    let Some(tools) = fixtures::tools() else {
        return;
    };
    let saved = |keys: bool| -> Vec<u8> {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tones.wav");
        super::edit_tests::tones(&tools, &path, false);
        let original = std::fs::read(&path).unwrap();
        let mut fx = open(tmp, &path);
        if keys {
            fx.typed(Key::CloseCurlyBracket, Modifiers::SHIFT, '}');
            fx.key(Key::ArrowDown, Modifiers::NONE);
            fx.key(Key::M, Modifiers::SHIFT);
            fx.key(Key::Space, Modifiers::NONE);
            fx.drv.until(&mut fx.win, 20, |w| w.marks.t > 0.3);
            fx.key(Key::Space, Modifiers::NONE);
            fx.typed(Key::OpenBracket, Modifiers::NONE, '[');
            assert!(fx.win.as_opened() && !fx.win.has_edits(), "no edit");
            assert!(!fx.win.unsaved_nowhere(), "nothing to ask on close");
        }
        let ctx = fx.drv.ctx.clone();
        let view = fx.win.view();
        let rate = fx.win.timeline.rate;
        let (a, b) = ((1.0 * rate) as Tick, (2.0 * rate) as Tick);
        assert!(fx.win.timeline.cut(a, b, view).is_some());
        fx.win.edited(&ctx);
        fx.key(Key::S, command(false));
        fx.drv.until(&mut fx.win, 60, |w| w.save.is_none());
        assert!(fx.status().starts_with("saved "), "{}", fx.status());
        let bytes = std::fs::read(&path).unwrap();
        assert_ne!(bytes, original, "the edit was saved");
        bytes
    };
    assert!(saved(false) == saved(true), "the same bytes");
}

/// F1's lines for the player's keys (17 §7 A8): one text in both backends (the terminal's help is
/// `key_lines` too), none said window-only — a terminal delivers every one of them.
#[test]
fn pl_transport_the_help_names_the_player_keys() {
    for video in [true, false] {
        let lines = key_lines(video, true);
        let words = |key: &str| {
            (lines.iter())
                .find(|(k, _)| k == key)
                .map(|(_, w)| w.clone())
                .unwrap_or_else(|| panic!("no {key} line: {lines:#?}"))
        };
        assert_eq!(
            words("PgUp · PgDn"),
            "The chapter before, the next (none: back, on 60 s)"
        );
        assert_eq!(
            words("Home · End"),
            "The first frame, the last (playing stops there)"
        );
        assert_eq!(words("↑ · ↓"), "Volume up, down 5 % (0–100 %, for the run)");
        assert_eq!(words("Shift+M"), "Mute on, off (M alone: Mono → Stereo)");
        assert_eq!(
            words("[ · ] · { · } · \\"),
            "Speed ×0.9 · ×1.1 · ×0.5 · ×2 · 1× again (\\ or ₩; 0.25×–4×)"
        );
        assert!(!lines.iter().any(|(_, w)| w.contains("window only")));
    }
}
