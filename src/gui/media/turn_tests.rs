//! VW-orient in the video window (owner messages 35–38): `R` / `L` turn the picture a quarter,
//! an edit like the others, shown turned at once; Save writes a turn alone the standard way per
//! format — an MP4's or a MOV's `tkhd` matrix, Matroska's roll — and a turn with other edits
//! re-encoded turned; every Save's file read back for the orientation it was meant to have.

use super::*;

/// 07 §3: the journal keeps the turn (`turn q`, quarters clockwise) after In / Out; a journal
/// written before the turn existed reads as none; a turn alone is an edit (the journal of it is
/// not one with nothing in it) and its row says so.
#[test]
fn the_journal_keeps_a_turn_and_an_older_journal_reads_as_none() {
    let none = |edits: &file::Edits| journal::edits_hold_none(journal::Kind::Media, &edits.text());
    let whole = file::Edits {
        rate: 25.0,
        source: 100,
        clips: vec![(0, 100)],
        stereo: false,
        crop: None,
        marks: (None, None),
        turn: 0,
    };
    assert!(none(&whole));
    assert!(!whole.text().contains("turn"), "{}", whole.text());
    for q in 1..=3u8 {
        let turned = file::Edits {
            turn: q,
            ..whole.clone()
        };
        let text = turned.text();
        assert!(text.contains(&format!("\nturn {q}\n")), "{text}");
        assert_eq!(file::Edits::parse(&text).unwrap(), turned);
        assert!(!none(&turned), "{text}");
        assert_eq!(
            turned.summary(),
            format!("1 piece, turned {}°", u32::from(q) * 90)
        );
    }
    // An older journal: no turn line.
    let old = "rate 25.0\nsource 100\nstereo 0\ncrop none\nin none\nout none\nclip 0 50\n";
    assert_eq!(file::Edits::parse(old).unwrap().turn, 0);
    for bad in ["turn 0", "turn 4", "turn x"] {
        let text = old.replace("clip 0 50", &format!("{bad}\nclip 0 50"));
        assert!(file::Edits::parse(&text).is_err(), "{bad}");
    }
}

use crate::gui::testkit::Driver;
use crate::remote::{LocalFs, RemoteFs};
use eframe::egui::{Key, Modifiers};

pub(super) fn tools_or_skip() -> Option<Tools> {
    match ffmpeg::resolve() {
        Ok(t) => Some(t),
        Err(e) if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
            panic!("SOPEN_REQUIRE_FFMPEG is set but {e}")
        }
        Err(e) => {
            eprintln!("skipping media turn test: {e}");
            None
        }
    }
}

/// 2 s of 128×64 at 25 fps in four solid quarters — blue, red / green, white — with a quiet
/// sound, H.264 + AAC (`ext`: mp4, mov, mkv, …); `input` puts options before its `-i` (a
/// display rotation). An AVI's H.264 has no B-frames: AVI keeps no reordering times, and the
/// paused frame's decode of a short stretch gives nothing for one that has (a fixture's
/// choice, not this unit's).
pub(super) fn quarters_video(tools: &Tools, dst: &Path, input: &[&str]) {
    let plain = dst.with_extension(format!(
        "plain.{}",
        dst.extension().unwrap().to_string_lossy()
    ));
    let ok = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "color=white:s=128x64:r=25:d=2,\
             drawbox=x=0:y=0:w=64:h=32:color=blue:t=fill,\
             drawbox=x=64:y=0:w=64:h=32:color=red:t=fill,\
             drawbox=x=0:y=32:w=64:h=32:color=green:t=fill",
        ])
        .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"])
        .args([
            "-t", "2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac",
        ])
        .args(match dst.extension().is_some_and(|e| e == "avi") {
            true => &["-bf", "0"][..],
            false => &[],
        })
        .arg(&plain)
        .status()
        .unwrap()
        .success();
    assert!(ok, "fixture");
    let ok = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(input)
        .arg("-i")
        .arg(&plain)
        .args(["-map", "0", "-c", "copy"])
        .arg(dst)
        .status()
        .unwrap()
        .success();
    assert!(ok, "fixture remux");
    std::fs::remove_file(plain).unwrap();
}

/// A colour's letter: Blue, Red, Green, White — `?` for anything else.
fn letter([r, g, b]: [u8; 3]) -> char {
    match (r > 160, g > 160, b > 160, r < 90, g < 90, b < 90) {
        (true, true, true, ..) => 'W',
        (_, _, true, true, true, _) => 'B',
        (true, _, _, _, true, true) => 'R',
        _ if g > 90 && r < 90 && b < 90 => 'G',
        _ => '?',
    }
}

/// The quarters of an RGBA picture `w` wide, read at their middles: top left, top right,
/// bottom left, bottom right.
pub(super) fn quarters_of(rgba: &[u8], (w, h): (u32, u32)) -> String {
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        letter([rgba[i], rgba[i + 1], rgba[i + 2]])
    };
    [
        at(w / 4, h / 4),
        at(3 * w / 4, h / 4),
        at(w / 4, 3 * h / 4),
        at(3 * w / 4, 3 * h / 4),
    ]
    .iter()
    .collect()
}

/// The window's picture on screen, as its quarters.
fn shown(win: &MediaWindow) -> String {
    quarters_of(&win.shown_rgba, win.decode.expect("a video"))
}

/// ffmpeg ≥ 6 shows a turn (`-display_rotation`): an older one skips, unless CI requires
/// ffmpeg, where it must be new enough.
pub(super) fn turns_shown(tools: &Tools) -> bool {
    let major = ffmpeg::fixtures::ffmpeg_major(tools);
    if major.is_some_and(|m| m < 6) {
        assert!(
            std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_none(),
            "ffmpeg {major:?} has no -display_rotation"
        );
        eprintln!("skipping: ffmpeg {major:?} cannot show a turn");
        return false;
    }
    true
}

pub(super) struct Fixture {
    pub win: MediaWindow,
    pub drv: Driver,
    pub path: PathBuf,
    pub _tmp: tempfile::TempDir,
}

/// The window on a local quarters video named `name`, made with `input` before its `-i`.
pub(super) fn open_quarters(name: &str, input: &[&str]) -> Option<Fixture> {
    let tools = tools_or_skip()?;
    if !turns_shown(&tools) {
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(name);
    quarters_video(&tools, &path, input);
    let media = Media::probe(&path).unwrap();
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
    win.sink = Sink::Null;
    let mut fx = Fixture {
        win,
        drv: Driver::new(900.0, 700.0),
        path,
        _tmp: tmp,
    };
    fx.settle();
    Some(fx)
}

impl Fixture {
    /// Passes until the frame asked for is on screen, of the picture as turned now.
    pub fn settle(&mut self) {
        self.drv.until(&mut self.win, 30, |w| {
            w.tex.is_some()
                && w.frame_ready()
                && w.map.is_some()
                && w.shown_rgba.len() == w.decode.map_or(0, |(a, b)| (a * b * 4) as usize)
        });
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.drv.key(&mut self.win, key, modifiers);
        self.settle();
    }
}

/// Owner messages 35–36: `R` turns the picture a quarter clockwise, `L` counter-clockwise, at
/// once on screen — the frame decoded turned, its size the turned one — an edit: unsaved, an
/// undo step, the status row's angle; turned back (R then L, four R) nothing is unsaved. A
/// rectangle drawn before a turn turns with the picture (the rectangle test below). Shift+L is
/// still the loop.
#[test]
fn r_and_l_turn_the_picture_on_screen_as_an_edit() {
    let Some(mut fx) = open_quarters("q.mp4", &[]) else {
        return;
    };
    assert_eq!(shown(&fx.win), "BRGW");
    assert_eq!(fx.win.decode, Some((128, 64)));
    fx.win.sel.set([4, 4, 20, 10]);
    fx.key(Key::R, Modifiers::NONE);
    assert_eq!(fx.win.timeline.turn(), 1);
    assert_eq!(fx.win.decode, Some((64, 128)));
    assert_eq!(fx.win.media.video, Some((64, 128)));
    assert_eq!(shown(&fx.win), "GBWR", "a quarter clockwise");
    assert!(fx.win.unsaved());
    assert_eq!(
        fx.win.crop(),
        Some([50, 4, 10, 20]),
        "the rectangle turned with the picture"
    );
    assert_eq!(fx.win.status.text, "turned 90° clockwise");
    assert!(
        fx.win.about().contains("64×128 · 90°"),
        "{}",
        fx.win.about()
    );
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(shown(&fx.win), "BRGW");
    assert!(!fx.win.unsaved(), "R then L is the file again");
    assert!(!fx.win.about().contains('°'), "{}", fx.win.about());
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(shown(&fx.win), "RWBG", "a quarter counter-clockwise");
    assert_eq!(fx.win.status.text, "turned 90° counter-clockwise");
    assert!(fx.win.about().contains("· 270°"), "{}", fx.win.about());
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(shown(&fx.win), "WGRB");
    assert_eq!(fx.win.decode, Some((128, 64)));
    for _ in 0..2 {
        fx.key(Key::L, Modifiers::NONE);
    }
    assert!(!fx.win.unsaved(), "four quarters are none");
    assert!(fx.win.timeline.can_undo());
    // Undo and Redo bring the turn back with their step, on screen.
    fx.key(Key::Z, crate::gui::testkit::command(false));
    assert_eq!(fx.win.timeline.turn(), 1);
    assert_eq!(shown(&fx.win), "GBWR");
    assert!(fx.win.unsaved());
    fx.key(Key::Z, crate::gui::testkit::command(true));
    assert_eq!(shown(&fx.win), "BRGW");
    // Shift+L is the loop, never a turn.
    let looping = fx.win.looping;
    fx.key(Key::L, Modifiers::SHIFT);
    assert_eq!(fx.win.looping, !looping);
    assert_eq!(fx.win.timeline.turn(), 0);
    // With Cmd/Ctrl or Alt it is another key.
    fx.key(Key::R, Modifiers::ALT);
    assert_eq!(fx.win.timeline.turn(), 0);
}

/// A file that already shows turned (its matrix, research A5) turns from where it shows: R on a
/// file ffprobe says is at 90 (counter-clockwise) shows it upright.
#[test]
fn a_file_shown_turned_turns_from_where_it_shows() {
    let Some(mut fx) = open_quarters("q.mp4", &["-display_rotation", "90"]) else {
        return;
    };
    assert_eq!(fx.win.media.rotation, 270);
    assert_eq!(shown(&fx.win), "RWBG");
    assert!(
        fx.win.about().contains("(rotated 270°)"),
        "{}",
        fx.win.about()
    );
    fx.key(Key::R, Modifiers::NONE);
    assert_eq!(shown(&fx.win), "BRGW");
    assert_eq!(fx.win.decode, Some((128, 64)));
    fx.key(Key::R, Modifiers::NONE);
    assert_eq!(shown(&fx.win), "GBWR");
}

/// Owner message 36 ("회전은 뷰어 모드일때는 항상 가능"): a file at a revision turns on screen
/// only — nothing unsaved, no undo step, said so.
#[test]
fn a_file_at_a_revision_turns_on_screen_only() {
    let Some(mut fx) = open_quarters("q.mp4", &[]) else {
        return;
    };
    crate::gui::Window::set_read_only(&mut fx.win, true);
    fx.key(Key::R, Modifiers::NONE);
    assert_eq!(shown(&fx.win), "GBWR");
    assert!(!fx.win.unsaved() && !fx.win.timeline.can_undo());
    assert!(
        fx.win.status.text.contains("on screen only"),
        "{}",
        fx.win.status.text
    );
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(shown(&fx.win), "BRGW");
}

// ---- Save (VW-orient's table, 01 §6) ----

/// The first picture of `path` as ffmpeg shows it (its matrix or roll applied), as quarters.
pub(super) fn first_frame(tools: &Tools, path: &Path) -> String {
    let size = Media::probe(path).unwrap().video.unwrap();
    let out = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    quarters_of(&out.stdout, size)
}

/// Every packet of every stream as ffprobe reads it from the file — its stream, pts, dts, size
/// and an MD5 of its data, one line each, nothing remuxed on the way: the same before and after
/// means not one packet of picture, sound or subtitles changed, nor moved in time (ffmpeg 8's
/// stream copy moved a file that starts before 0 — AAC's or Opus's priming — later, chapters
/// and all; PR #235's Ubuntu CI). The side data a demuxer hands with a packet (a display matrix
/// read from the container, the priming's skip) is not the packet's, and not listed.
pub(super) fn packets(tools: &Tools, path: &Path) -> String {
    let out = std::process::Command::new(&tools.ffprobe)
        .args(["-v", "error", "-show_entries"])
        .arg("packet=stream_index,pts,dts,size,data_hash")
        .args(["-show_data_hash", "MD5", "-of", "csv"])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let list = String::from_utf8(out.stdout).unwrap();
    assert!(list.lines().count() > 10, "packets listed: {list}");
    list
}

/// The byte offsets where `a` and `b` differ (both the same length).
fn changed(a: &[u8], b: &[u8]) -> Vec<usize> {
    assert_eq!(a.len(), b.len(), "the same length");
    (0..a.len()).filter(|&i| a[i] != b[i]).collect()
}

impl Fixture {
    /// ⌘S, and passes until it has ended and the picture it left is on screen.
    pub fn save(&mut self) {
        self.save_only();
        self.settle();
    }

    /// ⌘S, and passes until it has ended.
    pub fn save_only(&mut self) {
        self.drv
            .key(&mut self.win, Key::S, crate::gui::testkit::command(false));
        self.drv.until(&mut self.win, 120, |w| w.save.is_none());
    }

    pub fn texts(&self) -> String {
        let mut all = self.win.notices.clone();
        all.push(self.win.status.text.clone());
        all.join("\n")
    }

    pub fn saved(&self) -> bool {
        self.win.status.text.starts_with("saved ")
    }
}

/// VW-orient's MP4 / MOV row: a turn alone is saved as the picture track's `tkhd` matrix —
/// the file byte for byte but inside those 36 bytes, every packet the same; ffprobe reads the
/// turn (counter-clockwise −90 for R), ffmpeg shows the first picture turned, and the window
/// plays the saved file turned by its own matrix, nothing unsaved.
#[test]
fn a_turn_alone_of_an_mp4_or_a_mov_is_its_matrix_alone() {
    for name in ["q.mp4", "q.mov"] {
        let Some(mut fx) = open_quarters(name, &[]) else {
            return;
        };
        let tools = fx.win.media.tools.clone();
        let before = std::fs::read(&fx.path).unwrap();
        let hashes = packets(&tools, &fx.path);
        fx.key(Key::R, Modifiers::NONE);
        fx.save();
        assert!(fx.saved(), "{name}: {}", fx.texts());
        assert!(fx.win.notices.is_empty(), "{name}: {}", fx.texts());
        let after = std::fs::read(&fx.path).unwrap();
        let id = fx.win.media.probe.video_id.expect("a track ID");
        let m =
            ffmpeg::tkhd::find(&mut std::io::Cursor::new(&after), after.len() as u64, id).unwrap();
        let diff = changed(&before, &after);
        assert!(!diff.is_empty(), "{name}");
        assert!(
            diff.iter()
                .all(|&i| (m.at..m.at + 36).contains(&(i as u64))),
            "{name}: bytes changed outside the matrix: {diff:?}"
        );
        assert_eq!(
            ffmpeg::fixtures::ffprobe_rotation(&tools, &fx.path),
            Some(-90)
        );
        assert_eq!(packets(&tools, &fx.path), hashes, "{name}");
        assert_eq!(first_frame(&tools, &fx.path), "GBWR", "{name}");
        // The window plays the file as saved: turned by its own matrix, nothing unsaved.
        assert_eq!(fx.win.timeline.turn(), 0);
        assert!(!fx.win.unsaved());
        assert_eq!(fx.win.media.rotation, 90);
        assert_eq!(shown(&fx.win), "GBWR", "{name}");
    }
}

/// research A5: a file already at 90 (counter-clockwise) — `R` brings it to none (an identity
/// matrix: ffprobe reads no rotation), `L` to 180.
#[test]
fn a_file_at_90_turns_by_its_matrix_r_to_none_l_to_180() {
    for (key, want, frame) in [(Key::R, None, "BRGW"), (Key::L, Some(180), "WGRB")] {
        let Some(mut fx) = open_quarters("q.mp4", &["-display_rotation", "90"]) else {
            return;
        };
        let tools = fx.win.media.tools.clone();
        assert_eq!(
            ffmpeg::fixtures::ffprobe_rotation(&tools, &fx.path),
            Some(90)
        );
        fx.key(key, Modifiers::NONE);
        fx.save();
        assert!(fx.saved(), "{key:?}: {}", fx.texts());
        let read = ffmpeg::fixtures::ffprobe_rotation(&tools, &fx.path).map(|d| d.abs());
        assert_eq!(read, want, "{key:?}");
        assert_eq!(first_frame(&tools, &fx.path), frame, "{key:?}");
    }
}

/// A Matroska file with more than one sound (one titled), subtitles, chapters and an
/// attachment: the quarters video and its sound, remuxed with them.
fn rich_mkv(tools: &Tools, dir: &Path) -> PathBuf {
    let plain = dir.join("q.mkv");
    quarters_video(tools, &plain, &[]);
    let srt = dir.join("s.srt");
    std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nhello\n").unwrap();
    let meta = dir.join("meta.txt");
    std::fs::write(
        &meta,
        ";FFMETADATA1\ntitle=Rich\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=One\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Two\n",
    )
    .unwrap();
    let note = dir.join("note.txt");
    std::fs::write(&note, "attached\n").unwrap();
    let rich = dir.join("rich.mkv");
    let ok = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(&plain)
        .args(["-f", "lavfi", "-i", "sine=f=880:r=48000:d=2", "-i"])
        .arg(&srt)
        .arg("-i")
        .arg(&meta)
        .args(["-map", "0", "-map", "1", "-map", "2"])
        .args(["-map_metadata", "3", "-map_chapters", "3"])
        .args(["-c:v", "copy", "-c:a", "aac", "-c:s", "srt"])
        .args(["-metadata:s:a:1", "title=Commentary", "-attach"])
        .arg(&note)
        .args(["-metadata:s:t", "mimetype=text/plain", "-t", "2"])
        .arg(&rich)
        .status()
        .unwrap()
        .success();
    assert!(ok, "rich fixture");
    rich
}

/// The window on `path` (a local file already made).
fn open_at(path: PathBuf, tmp: tempfile::TempDir) -> Fixture {
    let media = Media::probe(&path).unwrap();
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
    win.sink = Sink::Null;
    let mut fx = Fixture {
        win,
        drv: Driver::new(900.0, 700.0),
        path,
        _tmp: tmp,
    };
    fx.settle();
    fx
}

/// ffprobe's view of `path`: streams by type, codec and title, the attachment's name, the
/// chapters' titles.
fn kept(tools: &Tools, path: &Path) -> Vec<String> {
    let json = ffmpeg::probe_json(tools, &Input::path(path), "f").unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let mut out: Vec<String> = v["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            format!(
                "{} {} {} {}",
                s["codec_type"], s["codec_name"], s["tags"]["title"], s["tags"]["filename"]
            )
        })
        .collect();
    out.extend(
        v["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| format!("chapter {} {}", c["start_time"], c["tags"]["title"])),
    );
    out.push(format!("title {}", v["format"]["tags"]["title"]));
    out
}

/// VW-orient's MKV / WebM row: a turn alone is Matroska's `ProjectionPoseRoll` (ffmpeg's stream
/// copy with `-display_rotation`): every packet the same, every stream, title, chapter and the
/// attachment kept; ffprobe reads the turn, ffmpeg shows the first picture turned; Save says
/// once that some players ignore it.
#[test]
fn a_turn_alone_of_an_mkv_is_its_roll_and_keeps_every_stream() {
    let Some(tools) = tools_or_skip() else {
        return;
    };
    if !turns_shown(&tools) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = rich_mkv(&tools, tmp.path());
    let (hashes, streams) = (packets(&tools, &path), kept(&tools, &path));
    // Five streams (the picture, two sounds, the subtitles, the attachment), two chapters, the
    // title.
    assert_eq!(streams.len(), 8, "{streams:?}");
    let mut fx = open_at(path.clone(), tmp);
    fx.key(Key::R, Modifiers::NONE);
    fx.save();
    assert!(fx.saved(), "{}", fx.texts());
    assert!(fx.texts().contains(file::ROLL_NOTE), "{}", fx.texts());
    assert_eq!(ffmpeg::fixtures::ffprobe_rotation(&tools, &path), Some(-90));
    assert_eq!(packets(&tools, &path), hashes);
    assert_eq!(kept(&tools, &path), streams);
    assert_eq!(first_frame(&tools, &path), "GBWR");
    assert_eq!(shown(&fx.win), "GBWR");
    assert!(!fx.win.unsaved());
}

/// A turn with another edit is rendered turned (the input's `-display_rotation`), as any edit
/// is: no matrix in the result, its picture the turned one.
#[test]
fn a_turn_with_a_cut_is_re_encoded_turned() {
    let Some(mut fx) = open_quarters("q.mp4", &["-display_rotation", "90"]) else {
        return;
    };
    let tools = fx.win.media.tools.clone();
    fx.key(Key::L, Modifiers::NONE);
    let view = fx.win.view();
    let half = fx.win.timeline.source / 2;
    assert!(fx.win.timeline.set_clips(
        vec![Clip {
            start: 0,
            end: half
        }],
        view
    ));
    fx.save();
    assert!(fx.saved(), "{}", fx.texts());
    assert_eq!(ffmpeg::fixtures::ffprobe_rotation(&tools, &fx.path), None);
    let probe = Media::probe(&fx.path).unwrap();
    assert_eq!(probe.video, Some((128, 64)));
    assert!((probe.duration - 1.0).abs() < 0.1, "{}", probe.duration);
    assert_eq!(first_frame(&tools, &fx.path), "WGRB");
}

/// A container with no field for a turn (AVI): a turn alone is rendered into the picture, and
/// Save says so — never a silent loss, never a turn dropped.
#[test]
fn a_format_without_a_turn_field_is_re_encoded_turned_and_says_so() {
    let Some(mut fx) = open_quarters("q.avi", &[]) else {
        return;
    };
    let tools = fx.win.media.tools.clone();
    fx.key(Key::R, Modifiers::NONE);
    assert!(fx.texts().contains("Save re-encodes"), "{}", fx.texts());
    // (Its paused frame is not waited for after: the AVI Save writes has B-frames, which the
    // paused frame's decode of a short stretch of an AVI does not show — see the fixture.)
    fx.save_only();
    assert!(fx.saved(), "{}", fx.texts());
    assert!(fx.texts().contains("no field for a turn"), "{}", fx.texts());
    assert_eq!(first_frame(&tools, &fx.path), "GBWR");
}

/// The crop is drawn on the turned picture, and Export crops the turned picture by it.
#[test]
fn export_crops_the_turned_picture() {
    let Some(mut fx) = open_quarters("q.mp4", &[]) else {
        return;
    };
    let tools = fx.win.media.tools.clone();
    fx.key(Key::R, Modifiers::NONE);
    // The turned picture's bottom half, white and red (64 wide, 128 high): outside the file's
    // own frame (128 × 64) — a crop held to that would fail or be cut.
    fx.win.sel.set([0, 64, 64, 64]);
    fx.drv.key(&mut fx.win, Key::E, Modifiers::NONE);
    fx.drv.until(&mut fx.win, 120, |w| w.job.is_none());
    assert!(
        fx.win.status.text.starts_with("exported "),
        "{}",
        fx.texts()
    );
    let dir = fx.path.parent().unwrap();
    let cut = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains(".cut-"))
        .expect("the export");
    let probe = Media::probe(&cut).unwrap();
    assert_eq!(probe.video, Some((64, 64)));
    let frame = first_frame(&tools, &cut);
    assert_eq!(&frame[..2], "WR", "{frame}");
}

/// VW-orient's WebM row: a turn alone is Matroska's roll (a stream copy keeps VP8 / VP9 and
/// Opus), though Save cannot write a WebM's other edits back (H.264 does not go in it): the
/// turn saves, a cut with it is refused as before. Its sound is Opus, whose priming starts the
/// file before 0: every packet must keep its time through the copy.
#[test]
fn a_webm_turn_alone_saves_as_its_roll_though_its_edits_cannot() {
    let Some(tools) = tools_or_skip() else {
        return;
    };
    if !turns_shown(&tools) {
        return;
    }
    let encoders = ffmpeg::available_encoders(&tools).unwrap();
    if !(encoders.contains("libvpx") && encoders.contains("libopus")) {
        assert!(
            std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_none(),
            "ffmpeg has no libvpx or no libopus"
        );
        eprintln!("skipping: this ffmpeg has no libvpx (VP8) or no libopus");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("q.webm");
    let ok = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "color=white:s=128x64:r=25:d=2,\
             drawbox=x=0:y=0:w=64:h=32:color=blue:t=fill,\
             drawbox=x=64:y=0:w=64:h=32:color=red:t=fill,\
             drawbox=x=0:y=32:w=64:h=32:color=green:t=fill",
        ])
        .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"])
        .args(["-c:v", "libvpx", "-b:v", "1M", "-c:a", "libopus", "-t", "2"])
        .arg(&path)
        .status()
        .unwrap()
        .success();
    assert!(ok, "webm fixture");
    let hashes = packets(&tools, &path);
    let mut fx = open_at(path.clone(), tmp);
    // A cut with the turn: a render, which WebM cannot take back.
    fx.key(Key::R, Modifiers::NONE);
    let view = fx.win.view();
    let half = fx.win.timeline.source / 2;
    fx.win.timeline.set_clips(
        vec![Clip {
            start: 0,
            end: half,
        }],
        view,
    );
    let why = fx.win.save_block().expect("a render is blocked");
    assert!(why.contains("back as .webm"), "{why}");
    fx.key(Key::Z, crate::gui::testkit::command(false));
    assert!(fx.win.timeline.only_turn());
    assert!(fx.win.save_block().is_none());
    fx.save();
    assert!(fx.saved(), "{}", fx.texts());
    assert!(fx.texts().contains(file::ROLL_NOTE), "{}", fx.texts());
    assert_eq!(ffmpeg::fixtures::ffprobe_rotation(&tools, &path), Some(-90));
    assert_eq!(packets(&tools, &path), hashes);
    assert_eq!(first_frame(&tools, &path), "GBWR");
}

/// Save As of a turn alone writes a new file through the render (07 §7: Save As always
/// renders): turned in its pixels, no matrix — a known re-encode, said by its words.
#[test]
fn save_as_of_a_turn_renders_it_turned() {
    let Some(tools) = tools_or_skip() else {
        return;
    };
    if !turns_shown(&tools) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("q.mp4");
    quarters_video(&tools, &src, &[]);
    let mut media = Media::probe(&src).unwrap();
    let mut timeline = Timeline::new(media.rate(), media.ticks());
    timeline.set_turn(1, View::default());
    media.set_turn(timeline.turn());
    let spec = edit_spec(&media, &timeline, (0, timeline.len()), None);
    let mut producer = file::MediaProducer {
        media: Arc::new(media),
        spec,
        work_root: tmp.path().join("exports"),
        hold: None,
        held: Arc::default(),
        before_copy: None,
    };
    let folder = tmp.path().join("out");
    std::fs::create_dir(&folder).unwrap();
    let dest = folder.join("q.edited.mp4");
    let decision = super::super::binary::Decision::new();
    let ctl = save_as::Ctl::new(&decision, &|_| {});
    let outcome = save_as::write(&dest, save_as::Size::About(1 << 20), &mut producer, &ctl);
    assert!(
        matches!(outcome, save_as::Outcome::Saved { .. }),
        "{}",
        outcome.line()
    );
    assert_eq!(ffmpeg::fixtures::ffprobe_rotation(&tools, &dest), None);
    assert_eq!(Media::probe(&dest).unwrap().video, Some((64, 128)));
    assert_eq!(first_frame(&tools, &dest), "GBWR");
}

/// The roll's stream check (VW-orient): a stream, a chapter, a title or a tag the copy would
/// not carry is named; what a remux writes anew — sizes, rates, the muxer, Matroska's
/// statistics tags, the display matrix itself — is not a loss.
#[test]
fn the_roll_copy_check_names_what_would_be_lost() {
    let before = r#"{"streams":[
        {"index":0,"codec_type":"video","codec_name":"h264","width":64,"height":32,
         "disposition":{"default":1},"tags":{"DURATION":"00:00:02.000","BPS-eng":"9"}},
        {"index":1,"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"48000",
         "disposition":{"default":0},"tags":{"title":"Commentary","language":"eng"}},
        {"index":2,"codec_type":"subtitle","codec_name":"subrip","disposition":{},"tags":{}}],
        "chapters":[{"start_time":"0.000000","end_time":"1.000000","tags":{"title":"One"}}],
        "format":{"filename":"a.mkv","size":"100","bit_rate":"5",
                  "tags":{"title":"Rich","ENCODER":"x"}}}"#;
    let same = r#"{"streams":[
        {"index":0,"codec_type":"video","codec_name":"h264","width":64,"height":32,
         "disposition":{"default":1},"tags":{"DURATION":"00:00:02.001"},
         "side_data_list":[{"rotation":-90}]},
        {"index":1,"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"48000",
         "disposition":{"default":0},"tags":{"language":"eng","title":"Commentary"}},
        {"index":2,"codec_type":"subtitle","codec_name":"subrip","disposition":{},"tags":{}}],
        "chapters":[{"start_time":"0.000000","end_time":"1.000000","tags":{"title":"One"}}],
        "format":{"filename":"b.mkv","size":"120","bit_rate":"6",
                  "tags":{"title":"Rich","ENCODER":"Lavf"}}}"#;
    assert_eq!(
        file::not_carried(before, same).unwrap(),
        Vec::<String>::new()
    );
    let lost = r#"{"streams":[
        {"index":0,"codec_type":"video","codec_name":"h264","width":64,"height":32,
         "disposition":{"default":1},"tags":{}},
        {"index":1,"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"48000",
         "disposition":{"default":0},"tags":{"language":"eng"}}],
        "chapters":[],
        "format":{"tags":{}}}"#;
    let said = file::not_carried(before, lost).unwrap();
    assert_eq!(said.len(), 4, "{said:#?}");
    assert!(said[0].contains("Commentary"), "{said:#?}");
    assert!(said[1].contains("subrip"), "{said:#?}");
    assert!(said[2].starts_with("chapter 0–1000 ms"), "{said:#?}");
    assert!(said[3].contains("title=\"Rich\""), "{said:#?}");
}

/// A turn while the video plays: playback goes on from where it was, turned — a played frame
/// of the turned picture on screen — and the row still says the turn.
#[test]
fn a_turn_while_it_plays_plays_on_turned() {
    let Some(mut fx) = open_quarters("q.mp4", &[]) else {
        return;
    };
    fx.drv.key(&mut fx.win, Key::Space, Modifiers::NONE);
    fx.drv.until(&mut fx.win, 30, |w| {
        w.player.is_some() && w.tex_at.is_some_and(|(_, key)| key.is_none())
    });
    let plays = fx.win.plays;
    fx.drv.key(&mut fx.win, Key::R, Modifiers::NONE);
    assert!(fx.win.player.is_some(), "it plays on");
    assert!(fx.win.plays > plays, "playback started again, turned");
    // A played frame (no source frame asked for) of the turned size.
    fx.drv.until(&mut fx.win, 30, |w| {
        w.tex_at.is_some_and(|(_, key)| key.is_none())
            && w.shown_rgba.len() == (64 * 128 * 4) as usize
            && w.decode == Some((64, 128))
    });
    assert_eq!(shown(&fx.win), "GBWR");
    assert_eq!(fx.win.status.text, "turned 90° clockwise");
}

/// The close prompt guards a turn as any edit; turned back, closing asks nothing.
#[test]
fn closing_asks_about_a_turn_and_not_about_one_turned_back() {
    let Some(mut fx) = open_quarters("q.mp4", &[]) else {
        return;
    };
    fx.key(Key::R, Modifiers::NONE);
    assert!(!crate::gui::Window::close_requested(&mut fx.win));
    assert!(fx.win.prompt, "the prompt asks");
    fx.win.prompt = false;
    fx.key(Key::L, Modifiers::NONE);
    assert!(
        crate::gui::Window::close_requested(&mut fx.win),
        "nothing to ask"
    );
}

/// A video whose matrix mirrors it is not turned: a turn's absolute rotation would drop the
/// mirror — refused, said, never silently lost.
#[test]
fn a_mirrored_video_is_not_turned() {
    let Some(mut fx) = open_quarters("q.mp4", &["-display_rotation", "0", "-display_hflip"]) else {
        return;
    };
    assert!(fx.win.media.probe.mirrored);
    fx.drv.key(&mut fx.win, Key::R, Modifiers::NONE);
    assert_eq!(fx.win.timeline.turn(), 0);
    assert!(!fx.win.unsaved());
    assert!(
        fx.win.status.text.contains("mirrors it"),
        "{}",
        fx.win.status.text
    );
}

/// An MP4 whose picture matrix is not a plain turn (here, scaled) cannot take a turn in it: Save
/// renders the turn into the picture instead, and says why.
#[test]
fn a_matrix_that_is_no_plain_turn_is_rendered_turned_and_said() {
    let Some(tools) = tools_or_skip() else {
        return;
    };
    if !turns_shown(&tools) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("q.mp4");
    quarters_video(&tools, &path, &[]);
    let id = Media::probe(&path).unwrap().probe.video_id.unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    let m = ffmpeg::tkhd::find(&mut std::io::Cursor::new(&bytes), bytes.len() as u64, id).unwrap();
    let at = m.at as usize;
    for (k, v) in [0x2_0000i32, 0, 0, 0, 0x2_0000, 0, 0, 0, 0x4000_0000]
        .iter()
        .enumerate()
    {
        bytes[at + 4 * k..at + 4 * k + 4].copy_from_slice(&v.to_be_bytes());
    }
    std::fs::write(&path, &bytes).unwrap();
    let mut fx = open_at(path.clone(), tmp);
    assert_eq!(fx.win.media.rotation, 0);
    fx.key(Key::R, Modifiers::NONE);
    fx.save();
    assert!(fx.saved(), "{}", fx.texts());
    assert!(
        fx.texts().contains(
            "its display matrix is not a plain turn: the turn was written into the picture"
        ),
        "{}",
        fx.texts()
    );
    assert_eq!(ffmpeg::fixtures::ffprobe_rotation(&tools, &path), None);
    assert_eq!(first_frame(&tools, &path), "GBWR");
}

/// The hook's turn (`SOPEN_STATE` `op=r`) is the key's: a mirrored video is refused there too —
/// never saved with its mirror dropped — and a sound has no picture to turn.
#[test]
fn the_hooks_turn_is_refused_where_the_key_is() {
    let hooks = crate::gui::Hooks {
        state: crate::gui::State::parse("op=r").unwrap(),
        ..Default::default()
    };
    let mut media = super::tests::test_media(PathBuf::from("/nowhere/v.mp4"), Some((64, 32)), 2.0);
    let fresh = |m: &Media| Timeline::new(m.rate(), m.ticks());
    let mut timeline = fresh(&media);
    apply_state(&mut timeline, &media, &hooks).unwrap();
    assert_eq!(timeline.turn(), 1);
    media.probe.mirrored = true;
    let mut timeline = fresh(&media);
    let err = apply_state(&mut timeline, &media, &hooks).unwrap_err();
    assert!(format!("{err:#}").contains("mirrors it"), "{err:#}");
    assert_eq!(timeline.turn(), 0);
    let sound = super::tests::test_media(PathBuf::from("/nowhere/a.wav"), None, 2.0);
    let mut timeline = fresh(&sound);
    assert!(apply_state(&mut timeline, &sound, &hooks).is_err());
}

/// A phone's portrait video: its matrix a quarter turn with a translation beside it. A turn
/// alone is still written into that matrix (the translation not looked at, the canonical turn
/// written — ffmpeg's own form, no translation), never rendered.
#[test]
fn a_phones_matrix_with_a_translation_takes_the_turn_in_place() {
    let Some(tools) = tools_or_skip() else {
        return;
    };
    if !turns_shown(&tools) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("q.mp4");
    quarters_video(&tools, &path, &[]);
    let id = Media::probe(&path).unwrap().probe.video_id.unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    let m = ffmpeg::tkhd::find(&mut std::io::Cursor::new(&bytes), bytes.len() as u64, id).unwrap();
    let at = m.at as usize;
    // A quarter clockwise, moved down by the coded height, as a phone writes it.
    let phone: [i32; 9] = [0, 0x1_0000, 0, -0x1_0000, 0, 0, 64 << 16, 0, 0x4000_0000];
    for (k, v) in phone.iter().enumerate() {
        bytes[at + 4 * k..at + 4 * k + 4].copy_from_slice(&v.to_be_bytes());
    }
    std::fs::write(&path, &bytes).unwrap();
    let mut fx = open_at(path.clone(), tmp);
    assert_eq!(fx.win.media.rotation, 90);
    assert_eq!(shown(&fx.win), "GBWR");
    fx.key(Key::R, Modifiers::NONE);
    fx.save();
    assert!(fx.saved(), "{}", fx.texts());
    assert!(
        fx.win.notices.is_empty(),
        "the matrix took it: {}",
        fx.texts()
    );
    let after = std::fs::read(&path).unwrap();
    assert!(
        changed(&bytes, &after)
            .iter()
            .all(|&i| (at..at + 36).contains(&i)),
        "only the matrix"
    );
    assert_eq!(
        ffmpeg::fixtures::ffprobe_rotation(&tools, &path).map(i64::abs),
        Some(180)
    );
    assert_eq!(first_frame(&tools, &path), "WGRB");
}

/// The colour at source pixel (`x`, `y`) of the picture on screen (decoded at its source size:
/// the fixture is small).
fn colour_at(win: &MediaWindow, x: u32, y: u32) -> char {
    let (w, _) = win.decode.expect("a video");
    assert_eq!(win.decode, win.media.video, "decoded at its own size");
    let i = ((y * w + x) * 4) as usize;
    let p = &win.shown_rgba;
    letter([p[i], p[i + 1], p[i + 2]])
}

/// The colour in the middle of the drawn rectangle, on the picture on screen.
fn crop_colour(win: &MediaWindow) -> char {
    let [x, y, w, h] = win.crop().expect("a rectangle");
    colour_at(win, x + w / 2, y + h / 2)
}

/// The rectangle is an edit (the journal keeps it, the close prompt counts it, Export crops by
/// it): a turn turns it with the picture — the same pixels, in the turned frame — R, L, and
/// Undo / Redo across a turn alike; Export of the turned picture crops exactly those pixels.
#[test]
fn the_rectangle_turns_with_the_picture() {
    let Some(mut fx) = open_quarters("q.mp4", &[]) else {
        return;
    };
    let tools = fx.win.media.tools.clone();
    // The blue quarter (top left of 128 × 64).
    fx.win.sel.set([0, 0, 64, 32]);
    assert_eq!(crop_colour(&fx.win), 'B');
    fx.key(Key::R, Modifiers::NONE);
    assert_eq!(fx.win.crop(), Some([32, 0, 32, 64]), "a quarter clockwise");
    assert_eq!(crop_colour(&fx.win), 'B');
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(fx.win.crop(), Some([0, 0, 64, 32]), "back where it was");
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(
        fx.win.crop(),
        Some([0, 64, 32, 64]),
        "a quarter counter-clockwise"
    );
    assert_eq!(crop_colour(&fx.win), 'B');
    fx.key(Key::L, Modifiers::NONE);
    assert_eq!(fx.win.crop(), Some([64, 32, 64, 32]), "a half turn");
    assert_eq!(crop_colour(&fx.win), 'B');
    // Undo and Redo across the turns.
    fx.key(Key::Z, crate::gui::testkit::command(false));
    assert_eq!(fx.win.crop(), Some([0, 64, 32, 64]));
    fx.key(Key::Z, crate::gui::testkit::command(false));
    assert_eq!(fx.win.crop(), Some([0, 0, 64, 32]));
    fx.key(Key::Z, crate::gui::testkit::command(true));
    assert_eq!(fx.win.crop(), Some([0, 64, 32, 64]));
    assert_eq!(crop_colour(&fx.win), 'B');
    // Export crops the turned picture by it: all blue, 32 wide and 64 high.
    fx.drv.key(&mut fx.win, Key::E, Modifiers::NONE);
    fx.drv.until(&mut fx.win, 120, |w| w.job.is_none());
    assert!(
        fx.win.status.text.starts_with("exported "),
        "{}",
        fx.texts()
    );
    let cut = std::fs::read_dir(fx.path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains(".cut-"))
        .expect("the export");
    assert_eq!(Media::probe(&cut).unwrap().video, Some((32, 64)));
    assert_eq!(first_frame(&tools, &cut), "BBBB");
}

/// Save from the close prompt of a Save that lands with a note (here Matroska's roll note):
/// the Save landed, so the prompt never comes back — the window stays, the note said, nothing
/// unsaved — and the next close closes without asking.
#[test]
fn a_save_from_the_close_prompt_that_lands_with_a_note_asks_nothing_again() {
    let Some(mut fx) = open_quarters("q.mkv", &[]) else {
        return;
    };
    fx.key(Key::R, Modifiers::NONE);
    assert!(!crate::gui::Window::close_requested(&mut fx.win));
    fx.drv.until(&mut fx.win, 60, |w| w.prompt);
    fx.drv.idle(&mut fx.win, 2);
    let save = fx
        .drv
        .texts()
        .iter()
        .filter(|(_, _, t)| t == "Save")
        .map(|(r, _, _)| r.center())
        .next_back()
        .expect("the prompt's Save");
    fx.drv.click(&mut fx.win, save);
    fx.drv.until(&mut fx.win, 120, |w| w.save.is_none());
    fx.drv.idle(&mut fx.win, 3);
    assert!(fx.saved(), "{}", fx.texts());
    assert!(
        !fx.win.prompt,
        "a Save that landed asks nothing: {}",
        fx.texts()
    );
    assert!(!fx.win.close_ok, "it stays, for its note");
    assert!(fx.texts().contains(file::ROLL_NOTE), "{}", fx.texts());
    assert!(!fx.win.unsaved());
    assert!(
        crate::gui::Window::close_requested(&mut fx.win),
        "the next close closes"
    );
}
