//! PL-tracks (17 §5): which audio stream plays — sopen's first pick (the first stream ffprobe
//! marks `default`, else the first), mapped explicitly (`-map 0:a:N`) — and `#`, the next one in
//! file order, in the media window driven by real input events through its `ui`. Its sound goes
//! to a stand-in output (`Sink::Recording`, `Sink::Null`), never a device. The streams of a
//! fixture are told apart by their tone ([`fixtures::tracks`], [`fixtures::tone_hz`]). Needs
//! ffmpeg. No test bounds how late a sample is: they wait (with a ceiling for a hang) and check
//! what came.

use super::fixtures::{tone_hz, Tone};
use super::loop_list_tests::window;
use super::*;
use crate::ffmpeg::Track;
use crate::gui::playback::Recorder;
use crate::gui::testkit::{command, Driver};
use eframe::egui::{Event, Key, Modifiers};

/// `secs` s of `tones` at `dir`/`name` ([`fixtures::tracks`]), with a picture or not. `None` (the
/// test skips) without ffmpeg.
fn tracks(dir: &Path, name: &str, secs: u32, picture: bool, tones: &[Tone]) -> Option<PathBuf> {
    let tools = fixtures::tools()?;
    let path = dir.join(name);
    fixtures::tracks(&tools, &path, secs, picture, tones);
    Some(path)
}

/// A video of 8 s with two audio streams: the first 440 Hz, marked default, titled `Director`
/// and tagged `und`; the second 880 Hz, not marked, in Korean (`kor`).
fn two_tracks(dir: &Path) -> Option<PathBuf> {
    let first = Tone {
        language: Some("und"),
        title: Some("Director"),
        ..Tone::of(440, 2, true)
    };
    let second = Tone {
        language: Some("kor"),
        ..Tone::of(880, 2, false)
    };
    tracks(dir, "two.mkv", 8, true, &[first, second])
}

/// What `rec` is given of the decoder's sound from a few buffers after this call until `n` more
/// samples came.
fn next(drv: &mut Driver, win: &mut MediaWindow, rec: &'static Recorder, n: usize) -> Vec<f32> {
    let writes = rec.writes.load(SeqCst);
    drv.until(win, 20, |_| rec.writes.load(SeqCst) >= writes + 3);
    let from = rec.written();
    drv.until(win, 20, |_| rec.written() >= from + n);
    rec.since(from)
}

/// The tone heard next ([`next`]: a tenth of a second of it).
fn heard(drv: &mut Driver, win: &mut MediaWindow, rec: &'static Recorder) -> f64 {
    tone_hz(&next(drv, win, rec, 9_600))
}

/// `#` as the window sends it (egui-winit 0.37, a US layout): Shift+3 — the digit key, egui having
/// no key for `#` — with Shift, and its text, in one pass; the release in the next.
fn hash_as_the_window_sends_it(drv: &mut Driver, win: &mut MediaWindow) {
    let key = |pressed| Event::Key {
        key: Key::Num3,
        physical_key: Some(Key::Num3),
        pressed,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    };
    drv.frame(
        win,
        vec![key(true), Event::Text("#".into())],
        Modifiers::SHIFT,
    );
    drv.frame(win, vec![key(false)], Modifiers::NONE);
    drv.idle(win, 1);
}

/// `#` as a terminal sends it: its text alone (egui has no key for it, `term_input::key_of`).
fn hash_as_a_terminal_sends_it(drv: &mut Driver, win: &mut MediaWindow) {
    drv.frame(win, vec![Event::Text("#".into())], Modifiers::NONE);
    drv.idle(win, 1);
}

/// 17 §5: the first stream marked default plays first, else the first — whatever ffmpeg's own
/// pick, which prefers a stream marked default and then the one with the most channels
/// (measured on 8.0.1 and 9.1). (a) the second stream default, the first not: both pick the
/// second. (b) both default, stereo then 5.1, and (c) mono then stereo: ffmpeg's own pick is the
/// second — on the base, unmapped, playback played it — sopen's the first.
#[test]
fn pl_tracks_the_first_pick_plays_first() {
    let tmp = tempfile::tempdir().unwrap();
    let cases = [
        (
            "a.mkv",
            [Tone::of(440, 2, false), Tone::of(880, 2, true)],
            880.0,
        ),
        (
            "b.mkv",
            [Tone::of(440, 2, true), Tone::of(880, 6, true)],
            440.0,
        ),
        (
            "c.mkv",
            [Tone::of(440, 1, true), Tone::of(880, 2, true)],
            440.0,
        ),
    ];
    let mut heard = Vec::new();
    for (name, tones, _) in &cases {
        let Some(path) = tracks(tmp.path(), name, 8, false, tones) else {
            return;
        };
        let dir = tmp.path().join(name.replace('.', "-"));
        let rec = Recorder::new();
        let (mut win, mut drv) = window(&path, &dir, Sink::Recording(rec));
        drv.key(&mut win, Key::Space, Modifiers::NONE);
        heard.push(tone_hz(&next(&mut drv, &mut win, rec, 19_200)));
    }
    for ((name, _, want), got) in cases.iter().zip(&heard) {
        assert!(
            (got - want).abs() < 40.0,
            "{name}: {got:.0} Hz, not the first pick's {want} (all: {heard:?})"
        );
    }
}

/// `#` (17 §5) in a window of its own, as the window sends it (Shift+3's key and its text) and as
/// a terminal does (the text alone): the next stream, around the end, said `audio 2/2 — kor` —
/// its language, else (`und` is none) its title, `audio 1/2 — Director` — no view or zoom key
/// acting on the digit. Paused, nothing starts; the next Space plays the stream chosen. Playing,
/// it starts again at the playhead with the other stream — heard — said after the restart, and
/// the info row keeps `audio 2/2` while it is not the first pick. None of it is an edit.
#[test]
fn pl_tracks_hash_steps_the_audio_stream_in_both_key_shapes() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = two_tracks(tmp.path()) else {
        return;
    };
    let rec = Recorder::new();
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Recording(rec));
    assert_eq!(win.track, Some(0), "the first pick");
    let view = win.view;
    hash_as_the_window_sends_it(&mut drv, &mut win);
    assert_eq!(
        (win.track, win.status.text.as_str()),
        (Some(1), "audio 2/2 — kor")
    );
    assert_eq!((win.view == view, win.player.is_none()), (true, true));
    hash_as_a_terminal_sends_it(&mut drv, &mut win);
    assert_eq!(
        (win.track, win.status.text.as_str()),
        (Some(0), "audio 1/2 — Director")
    );
    hash_as_the_window_sends_it(&mut drv, &mut win);
    assert_eq!(
        (win.plays, win.player.is_none()),
        (0, true),
        "paused: nothing starts"
    );
    // The next Space plays the stream chosen.
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    let second = heard(&mut drv, &mut win, rec);
    assert!((second - 880.0).abs() < 40.0, "the second stream: {second}");
    // Playing: a restart at the playhead, the first stream heard.
    drv.until(&mut win, 20, |w| w.marks.t > 0.5);
    hash_as_a_terminal_sends_it(&mut drv, &mut win);
    assert_eq!((win.plays, win.track), (2, Some(0)));
    assert!(
        win.played_from >= 0.5,
        "from the playhead: {}",
        win.played_from
    );
    assert_eq!(
        win.status.text, "audio 1/2 — Director",
        "said after the restart"
    );
    let first = heard(&mut drv, &mut win, rec);
    assert!((first - 440.0).abs() < 40.0, "the first stream: {first}");
    // The info row says the stream while it is not the first pick.
    win.status = Status::default();
    drv.idle(&mut win, 1);
    assert!(
        drv.find_text("audio 1/2").is_none(),
        "the first pick: unsaid"
    );
    hash_as_the_window_sends_it(&mut drv, &mut win);
    assert_eq!(win.plays, 3);
    win.status = Status::default();
    drv.idle(&mut win, 1);
    assert!(drv.find_text("audio 2/2").is_some(), "the info row");
    assert!(win.as_opened() && !win.has_edits(), "no edit");
    assert!(!win.unsaved_nowhere(), "nothing to ask on close");
}

/// `#` on a file with one audio stream says `one audio track`, on a video without sound `no audio
/// track`, and changes nothing.
#[test]
fn pl_tracks_one_stream_and_none_say_so() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(one) = tracks(tmp.path(), "one.mkv", 4, true, &[Tone::of(440, 2, true)]) else {
        return;
    };
    let none = tmp.path().join("none.mkv");
    fixtures::tracks(&fixtures::tools().unwrap(), &none, 4, true, &[]);
    for (path, said, track) in [
        (one, ONE_AUDIO_TRACK, Some(0)),
        (none, NO_AUDIO_TRACK, None),
    ] {
        let dir = path.with_extension("d");
        let (mut win, mut drv) = window(&path, &dir, Sink::Null);
        assert_eq!(win.track, track);
        hash_as_the_window_sends_it(&mut drv, &mut win);
        assert_eq!((win.track, win.status.text.as_str()), (track, said));
        drv.key(&mut win, Key::Space, Modifiers::NONE);
        hash_as_a_terminal_sends_it(&mut drv, &mut win);
        assert_eq!((win.track, win.plays), (track, 1), "{said}: no restart");
    }
}

/// The words: `audio 2/3`, then its language where it is not `und`, else its title.
#[test]
fn pl_tracks_the_words_name_the_language_else_the_title() {
    let track = |language: Option<&str>, title: Option<&str>| Track {
        language: language.map(str::to_string),
        title: title.map(str::to_string),
        ..Track::default()
    };
    let tracks = [
        track(Some("kor"), Some("Dub")),
        track(Some("und"), Some("Director")),
        track(Some("und"), None),
    ];
    assert_eq!(track_words(&tracks, 0, true), "audio 1/3 — kor");
    assert_eq!(track_words(&tracks, 1, true), "audio 2/3 — Director");
    assert_eq!(track_words(&tracks, 2, true), "audio 3/3");
    assert_eq!(
        track_words(&tracks, 0, false),
        "audio 1/3",
        "the info row's"
    );
}

/// Must-fix 2: every audio command of a playback on the second stream carries `-map 0:a:1` right
/// after its input — the first piece's (started by the playback) and the next piece's of an edit
/// list of two (started by its chain), and every restart's: a seek, a new decode size, a speed
/// change, the selection's loop. A new decode size that keeps the sound going (a terminal's)
/// starts no playback and opens no output: the stream chosen plays on. Each decode size is put
/// back to the window's own at once, so the window's own wish for it (`follow_decode`, after
/// [`DECODE_REST`]) starts nothing the test does not count. A stand-in ffmpeg records each
/// command line and runs the real one; a restart's commands are waited for, one a piece.
#[test]
fn pl_tracks_every_audio_command_maps_the_stream_chosen() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(path) = two_tracks(tmp.path()) else {
        return;
    };
    let tools = fixtures::tools().unwrap();
    let calls = tmp.path().join("calls");
    let recorder = fixtures::stand_in(
        tmp.path(),
        "recorder",
        &format!(
            "printf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"",
            calls.display(),
            tools.ffmpeg.display()
        ),
    );
    let rec = Recorder::new();
    let (mut win, mut drv) = window(&path, &tmp.path().join("own"), Sink::Recording(rec));
    Arc::make_mut(&mut win.media).tools.ffmpeg = recorder;
    let own = win.decode.expect("a picture");
    let audio = || -> Vec<String> {
        let said = std::fs::read_to_string(&calls).unwrap_or_default();
        (said.lines())
            .filter(|l| l.contains("-f f32le -ac"))
            .map(str::to_string)
            .collect()
    };
    // An edit list of two pieces: 5 s – 6 s removed.
    let ctx = drv.ctx.clone();
    let view = win.view();
    assert!(win.timeline.cut(50, 60, view).is_some());
    win.edited(&ctx);
    hash_as_a_terminal_sends_it(&mut drv, &mut win);
    assert_eq!(win.track, Some(1));
    // Each restart's commands are waited for before the next, one a piece it plays (from before
    // the cut, two; a looped selection, one): a decoder stopped at once may be killed before the
    // stand-in has said its line.
    let after = |drv: &mut Driver, win: &mut MediaWindow, n: usize| {
        let from = win.timeline.tick(win.played_from);
        let n = n + win.play_source(from).pieces.len();
        drv.until(win, 20, |_| audio().len() >= n);
        audio().len()
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    let n = after(&mut drv, &mut win, 0);
    // A seek, a new decode size, a speed, the selection's loop: each a restart.
    drv.until(&mut win, 20, |w| w.marks.t > 0.3);
    let plays = win.plays;
    drv.key(&mut win, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(win.plays, plays + 1, "the seek's restart");
    let n = after(&mut drv, &mut win, n);
    // Another decode size, then the window's own again at once (no pass between: the window's
    // own wish starts nothing): two restarts, the second one's commands waited for.
    win.redecode(&ctx, (96, 54));
    win.redecode(&ctx, own);
    assert_eq!(win.plays, plays + 3, "the decode sizes' restarts");
    let n = after(&mut drv, &mut win, n);
    // A terminal's, its own again at once: the sound goes on — no playback, no output opened.
    let opens = rec.opens.load(SeqCst);
    win.redecode_keeping_sound(&ctx, (128, 72));
    win.redecode_keeping_sound(&ctx, own);
    drv.idle(&mut win, 3);
    assert_eq!(win.plays, plays + 3, "the sound went on");
    assert_eq!(rec.opens.load(SeqCst), opens, "no output opened");
    drv.frame(&mut win, vec![Event::Text("}".into())], Modifiers::NONE);
    assert_eq!(win.plays, plays + 4, "the speed's restart");
    let n = after(&mut drv, &mut win, n);
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    win.marks = Marks {
        t: 4.1,
        in_s: Some(4.0),
        out_s: Some(4.6),
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    assert!(win.looped, "the selection loops");
    let looped = win.plays;
    let n = after(&mut drv, &mut win, n);
    drv.until(&mut win, 20, |w| w.plays > looped);
    after(&mut drv, &mut win, n);
    assert_eq!(win.decode, Some(own), "no decode size of the test's left");
    let said = audio();
    let input = format!("-i {} -map 0:a:1 -vn -sn ", path.display());
    assert!(said.len() >= 10, "{said:#?}");
    for line in &said {
        assert!(line.contains(&input), "{line}");
    }
}

/// 17 §3 rule 1 (A3): `#` changes what plays, never the file — a Save after it writes exactly the
/// bytes a Save of the same edit writes without it (a MOV: ffmpeg writes its bytes the same each
/// time), the stream chosen staying chosen once the window plays the saved file. A sound's window:
/// its waveform stays on the first pick, not read again for `#`.
#[test]
fn pl_tracks_save_writes_the_same_bytes_after_hash() {
    let Some(tools) = fixtures::tools() else {
        return;
    };
    let saved = |hash: bool| -> Vec<u8> {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("two.mov");
        fixtures::tracks(
            &tools,
            &path,
            4,
            false,
            &[Tone::of(440, 2, true), Tone::of(880, 1, false)],
        );
        let original = std::fs::read(&path).unwrap();
        let (mut win, mut drv) = window(&path, tmp.path(), Sink::Null);
        if hash {
            let waves = wave::starts(&path).len();
            hash_as_a_terminal_sends_it(&mut drv, &mut win);
            assert_eq!(win.status.text, "audio 2/2");
            drv.idle(&mut win, 3);
            assert_eq!(wave::starts(&path).len(), waves, "the waveform stays");
            assert!(win.as_opened() && !win.has_edits(), "no edit");
        }
        let ctx = drv.ctx.clone();
        let view = win.view();
        let rate = win.timeline.rate;
        let (a, b) = ((1.0 * rate) as Tick, (2.0 * rate) as Tick);
        assert!(win.timeline.cut(a, b, view).is_some());
        win.edited(&ctx);
        drv.key(&mut win, Key::S, command(false));
        drv.until(&mut win, 60, |w| w.save.is_none());
        assert!(win.status.text.starts_with("saved "), "{}", win.status.text);
        assert_eq!(win.track, Some(usize::from(hash)), "still chosen");
        let bytes = std::fs::read(&path).unwrap();
        assert_ne!(bytes, original, "the edit was saved");
        bytes
    };
    assert!(saved(false) == saved(true), "the same bytes");
}

/// Mono → Stereo (`M`, offered where the first stream is mono) pans a mono stream only, as Save
/// does (`ffmpeg.rs:1950-1956`): with it on, the mono first stream plays in both ears, and the
/// stereo second one `#` chose plays as it is — its right channel silent as in the file, never
/// its left copied over it.
#[test]
fn pl_tracks_mono_to_stereo_pans_a_mono_stream_only() {
    let Some(tools) = fixtures::tools() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("mono-then-stereo.mkv");
    let args = [
        "-f",
        "lavfi",
        "-i",
        "aevalsrc=0.5*sin(2*PI*440*t):c=mono:s=48000:d=8",
        "-f",
        "lavfi",
        "-i",
        "aevalsrc=0.5*sin(2*PI*880*t)|0:c=stereo:s=48000:d=8",
        "-map",
        "0",
        "-map",
        "1",
        "-c:a",
        "pcm_s16le",
        "-disposition:a:0",
        "default",
        "-disposition:a:1",
        "0",
    ];
    fixtures::make(&tools, &args, &path);
    let rec = Recorder::new();
    let (mut win, mut drv) = window(&path, tmp.path(), Sink::Recording(rec));
    assert!(win.media.mono_audio(), "Mono → Stereo is offered");
    drv.key(&mut win, Key::M, Modifiers::NONE);
    assert!(win.timeline.stereo(), "Mono → Stereo on");
    // Each side's root mean square, of interleaved left and right.
    let sides = |s: &[f32]| -> (f64, f64) {
        let rms = |side: usize| {
            let v: Vec<f64> = s
                .iter()
                .skip(side)
                .step_by(2)
                .map(|x| f64::from(*x))
                .collect();
            (v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt()
        };
        (rms(0), rms(1))
    };
    drv.key(&mut win, Key::Space, Modifiers::NONE);
    let (l, r) = sides(&next(&mut drv, &mut win, rec, 9_600));
    // At its full level, as Save pans it (`-ac 2` alone would give 3 dB less: 0.25).
    assert!(l > 0.3 && r > 0.3, "the mono stream in both ears: {l} {r}");
    hash_as_a_terminal_sends_it(&mut drv, &mut win);
    assert_eq!((win.track, win.plays), (Some(1), 2));
    let (l, r) = sides(&next(&mut drv, &mut win, rec, 9_600));
    assert!(l > 0.2 && r < 0.01, "the stereo stream as it is: {l} {r}");
}

/// Passes until `win`'s waveform has been read whole (or failed): its peaks.
fn whole_wave(drv: &mut Driver, win: &mut MediaWindow) -> wave::Source {
    let ended = |w: &MediaWindow| {
        let peaks = w.wave.as_ref().map(|d| d.peaks.lock().unwrap().clone());
        peaks.flatten().filter(|p| p.complete || p.error.is_some())
    };
    drv.until(win, 20, |w| ended(w).is_some());
    ended(win).expect("ended")
}

/// The largest |sample| of `samples`.
fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

/// Save writes no `-disposition`, and ffmpeg marks its first output stream default (8.0.1 and
/// 9.1, Matroska, MOV and M4A: `0,1` before, `1,0` after) — so the saved file's first pick can
/// be another stream than the file's was. The window plays the saved file's first pick, which its
/// waveform reads too, unless `#` chose a stream: that one it keeps (Save maps every stream, in
/// order). Three streams, the second marked default: 440 Hz stereo, quiet; 880 Hz mono, loud;
/// 660 Hz stereo, quiet.
#[test]
fn pl_tracks_a_save_plays_the_saved_files_first_pick_unless_hash_chose() {
    let Some(tools) = fixtures::tools() else {
        return;
    };
    for hash in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("three.mkv");
        let quiet = |hz| Tone {
            level: 0.1,
            ..Tone::of(hz, 2, false)
        };
        let loud = Tone {
            level: 0.8,
            ..Tone::of(880, 1, true)
        };
        fixtures::tracks(&tools, &path, 4, false, &[quiet(440), loud, quiet(660)]);
        let rec = Recorder::new();
        let (mut win, mut drv) = window(&path, tmp.path(), Sink::Recording(rec));
        assert_eq!(win.track, Some(1), "the first pick: the one marked default");
        if hash {
            hash_as_a_terminal_sends_it(&mut drv, &mut win);
            assert_eq!(win.track, Some(2), "chosen");
        }
        let ctx = drv.ctx.clone();
        let view = win.view();
        let rate = win.timeline.rate;
        let (a, b) = ((1.0 * rate) as Tick, (2.0 * rate) as Tick);
        assert!(win.timeline.cut(a, b, view).is_some());
        win.edited(&ctx);
        drv.key(&mut win, Key::S, command(false));
        drv.until(&mut win, 60, |w| w.save.is_none());
        assert!(win.status.text.starts_with("saved "), "{}", win.status.text);
        // The fixture's premise: Save's render (filter outputs, no `-disposition`) marked the
        // saved file's first stream default (8.0.1 and 9.1); an ffmpeg that kept the mark would
        // leave nothing here to tell apart.
        let pick = win.media.probe.first_pick();
        assert_eq!(
            pick,
            Some(0),
            "{hash}: Save moved the default mark to the first stream"
        );
        let (track, said) = match hash {
            true => (Some(2), Some("audio 3/3")),
            false => (pick, None),
        };
        assert_eq!(
            win.track, track,
            "{hash}: the saved file's first pick {pick:?}"
        );
        let wave = whole_wave(&mut drv, &mut win);
        win.status = Status::default();
        drv.idle(&mut win, 1);
        let words: Vec<String> = (drv.texts().into_iter())
            .map(|(_, _, t)| t)
            .filter(|t| t.starts_with("audio ") && t.contains('/'))
            .collect();
        assert_eq!(words, Vec::from_iter(said.map(str::to_string)), "{hash}");
        drv.key(&mut win, Key::Space, Modifiers::NONE);
        let played = next(&mut drv, &mut win, rec, 9_600);
        if hash {
            assert!((tone_hz(&played) - 660.0).abs() < 40.0, "the stream chosen");
        } else {
            // The waveform's stream is the one heard: both loud or both quiet.
            let (read, heard) = (
                wave.lanes[0].iter().fold(0.0f32, |m, b| m.max(b[1])),
                peak(&played),
            );
            assert_eq!(read > 0.3, heard > 0.3, "read {read}, heard {heard}");
        }
    }
}

/// The sound's line says its waveform's stream — the first pick — whole: its channels and its
/// rate, here a mono 22.05 kHz stream marked default after a stereo 44.1 kHz one that is not.
#[test]
fn pl_tracks_the_sound_line_says_the_first_picks_channels_and_rate() {
    let Some(tools) = fixtures::tools() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("rates.mkv");
    let args = [
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=44100:duration=3",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=880:sample_rate=22050:duration=3",
        "-map",
        "0",
        "-map",
        "1",
        "-ac:a:0",
        "2",
        "-c:a",
        "pcm_s16le",
        "-disposition:a:0",
        "0",
        "-disposition:a:1",
        "default",
    ];
    fixtures::make(&tools, &args, &path);
    let (win, _drv) = window(&path, tmp.path(), Sink::Null);
    assert_eq!(win.about(), "audio · mono · 22050 Hz · 0:03.00");
}

/// F1 names `#` (17 §7 A8), in a video's and in a sound's window alike.
#[test]
fn pl_tracks_the_help_names_hash() {
    for video in [true, false] {
        let lines = key_lines(video, true);
        let hash = lines
            .iter()
            .find(|(k, _)| k == "#")
            .map(|(_, w)| w.as_str());
        assert_eq!(hash, Some("The next audio track (typed; in file order)"));
    }
}
