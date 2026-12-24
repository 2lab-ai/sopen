//! The media window (spec §7): video plays in the window with sound, audio shows its waveform
//! (one lane per channel of a stereo file); both have a scrubbable timeline, Space play/pause
//! and the edits of message 13 — a drag (or `I`/`O` at the playhead) selects a stretch of the
//! timeline, Cmd/Ctrl+C copies it, Cmd/Ctrl+X cuts it (the gap closes), Delete removes it,
//! Cmd/Ctrl+V pastes at the playhead or over the selection, `M` makes a mono file stereo,
//! Cmd/Ctrl+Z / Shift+Cmd/Ctrl+Z undo and redo. Editing changes only the edit list
//! ([`timeline`]) and plays it at once; only Save (Cmd/Ctrl+S, F5) and Export run ffmpeg to
//! render it. `R` / `L` turn a video's picture a quarter (VW-orient): an entry of the edit list,
//! shown at once by every ffmpeg run's `-display_rotation`, which Save writes into an MP4's or
//! MOV's matrix or an MKV's or WebM's roll without a render when it is the only edit
//! ([`file::Route`]). Save writes back over the original ([`file`]: backup first, conflict-checked);
//! Export (`E`) writes `<stem>.cut-<in>-<out>.<ext>` next to it — never over anything. On video
//! a drag on the picture draws the crop rectangle in source pixels (rounded to even on export),
//! applied to the whole output.
//!
//! Save and Export are one render ([`crate::cut::render_edit`]) of the edit list from the one
//! [`Input`] every run on the file reads; they run on a worker thread in the window and
//! directly in the `SOPEN_AUTOSAVE` / `SOPEN_AUTOEXPORT` hooks. `sopen cut` keeps its own
//! export ([`crate::cut::cut_and_publish`]).
//!
//! Editing a streamed file (07 §3, §5.3, §9, §10): every edit is kept in a journal on the local
//! disk as well as in memory ([`crate::journal`]), and what an earlier session left is offered
//! back on open (Restore, Later, Discard). Save of a remote file — read through its URL or from
//! a fetched copy — keeps the original beside it as a hidden hard link, says so before and
//! after, and records each phase of its upload in the journal ([`file`]); after it lands the
//! window plays the staged render, and a stream's Source and byte server are closed. Save As
//! (Alt+Cmd/Ctrl+S, F7) renders the edit into a new local file ([`super::save_as`]). While a
//! Save runs nothing is edited; Esc stops it up to its rename.
//!
//! A file at a revision (03 §6.3, [`super::Window::set_read_only`]) plays and selects as any
//! other, but nothing is edited and no Save, Save As or Export starts — each says
//! [`AT_A_REVISION`] — and no journal is kept or looked for.

use super::display::SpanKey;
use super::image::{AT_A_REVISION, CANNOT_REPLACE};
use super::playback::{self, Piece, Player, Sink};
use super::save_as::{self, SaveAs};
use super::zoom;
use super::{Hooks, Map, Origin, Outcome, Selection, Status};
use crate::cut;
use crate::ffmpeg::{
    self, EditSpec, ExportPlan, Input, MediaKind, Probe, Rect as CropRect, Span, Tools,
};
use crate::journal::{self, Journal, Keep, Schedule};
use crate::stream::http::Kind;
use crate::stream::{Mark, ReaderKind, Source};
use anyhow::{bail, Context as _, Result};
use eframe::egui::{self, Color32, Key, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2};
use file::{Backup, Edits, LeftTemp, MediaFile, Row, Saved, Stage};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use timeline::{Clip, Tick, Timeline, View};

/// Closing was asked for during an export: what happens, and what a second close does (its own
/// row: read whole on a narrow window).
const CLOSE_AGAIN: &str = "the window closes when the export is done — close it again to close \
     it now; sopen still waits for the export and prints the result in the terminal";
/// Save and Export wait for ffmpeg to say what its H.264 encoder takes (a video above 8 bits).
const CHECKING_ENCODER: &str = "checking the encoder…";
/// The encoder gave no answer in [`ENCODER_TIME`]: Save and Export render 8-bit `yuv420p`,
/// which every H.264 encoder takes.
const ENCODER_TIMED_OUT: &str = "encoder check timed out; Export converts to 8-bit";
/// How long a window waits for the encoder's answer (the preview's time for it, 02 §4.3).
const ENCODER_TIME: Duration = Duration::from_secs(5);

/// The media window's own encoder question, running: its answer, and what stops it. Dropped —
/// the answer came, or the window went — its ffmpeg is stopped (killed; its thread reaps it).
struct Planning {
    rx: Receiver<Answer>,
    children: Arc<preview::Children>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Planning {
    fn drop(&mut self) {
        self.cancel.store(true, SeqCst);
        self.children.stop();
    }
}

/// What came of the encoder question.
enum Answer {
    /// The pixel formats ffmpeg's H.264 encoder takes.
    Takes(std::collections::HashSet<String>),
    /// None in its time.
    TimedOut,
    /// ffmpeg did not run, or the question was stopped.
    Nothing,
}

/// Closing was asked for while a save runs.
const CLOSES_AFTER_SAVE: &str = "the window closes when the save is done";
/// Closing waits for the newest edits to be written to the journal (07 §3).
const KEEPING_TO_CLOSE: &str = "keeping the edits…";
/// The spacing of the dim band's hatch over a waveform's unread part, in points.
const UNREAD_HATCH: f32 = 12.0;
/// What the stream reads for a place asked for, while it takes long.
const READING: &str = "reading the file up to the place asked for";

/// The window's title in its frame, in the manner of PC Shell's `File Edit`: a video, a sound.
const VIDEO_TITLE: &str = "Video Edit";
/// A video's view in a terminal (X7-video), under its transport row, as the image's
/// `crop and pixelize` row: the rectangle and the timeline's cut are drawn in the window.
pub(crate) const CROP_AND_CUT_IN_THE_WINDOW: &str = "crop and cut: F12 in the window";
/// Space on a remote screen (10 §8, T22): nothing plays here, no sound comes out of this
/// machine; the window plays it.
pub(crate) const PLAYS_IN_THE_WINDOW: &str = "F12 plays it in the window";
/// The media window's keys that are not F-keys, for its key help (F1, 08 §4a): a video's view
/// keys first, then playback's — the player's of 17 §5 among them, each one a terminal delivers
/// too, and dropping a file, which only a window gets (said so, and not on Wayland, where winit
/// sends no dropped file). `one`: a window of its own (1 is 100 % there; its last Esc opens the
/// folder, M40-esc). One text in both backends (T27): Space's two meanings, a terminal's on a
/// remote screen [`PLAYS_IN_THE_WINDOW`] (X7-video).
fn key_lines(video: bool, one: bool) -> Vec<(String, String)> {
    // A sound's window moves between displays too (17 §4); a video's says so with its view.
    let mut lines = match video {
        true => zoom::key_lines(one),
        false => vec![super::display::key_line()],
    };
    lines.extend(
        [
            (
                "Space",
                "Play, pause (in a terminal on a remote screen: F12 plays it in the window)",
            ),
            (
                "Shift+L",
                "Loop on, off (a video loops by default; played from inside the selection, \
                 the selection loops)",
            ),
            ("← → · Shift · Alt", "Back, on 1 s · 5 s · a frame"),
            (
                "PgUp · PgDn",
                "The chapter before, the next (none: back, on 60 s)",
            ),
            (
                "Home · End",
                "The first frame, the last (playing stops there)",
            ),
            ("↑ · ↓", "Volume up, down 5 % (0–100 %, for the run)"),
            ("Shift+M", "Mute on, off (M alone: Mono → Stereo)"),
            (
                "[ · ] · { · } · \\",
                "Speed ×0.9 · ×1.1 · ×0.5 · ×2 · 1× again (\\ or ₩; 0.25×–4×)",
            ),
            ("#", "The next audio track (typed; in file order)"),
            ("I · O", "The selection starts, ends at the playhead"),
            ("E", "Export In–Out (and the crop) into a new file"),
            (
                "< · >",
                "The folder's video or sound before, after (typed; the list's order)",
            ),
            (
                "Drop a file",
                "Opens it in place of this one — in a window of its own, a video or sound (in \
                 the window; not on Wayland)",
            ),
        ]
        .map(|(k, w)| (k.to_string(), w.to_string())),
    );
    if video {
        lines.push((
            "R · L".to_string(),
            "Turn the picture 90° clockwise · counter-clockwise (an edit; Save writes it)"
                .to_string(),
        ));
    }
    // A window of its own's last Esc opens the folder (M40-esc); hosted, the browser's help says
    // its Esc.
    if one {
        lines.push((
            "Esc".to_string(),
            "Leave full screen; else stop the export or the Save, clear the rectangle, then the \
             selection; else the file browser on its folder, the bar on this file"
                .to_string(),
        ));
    }
    lines
}

/// How long a new decode size waits for the view to rest (08 §4a): a wheel's or a drag's every
/// step never restarts the decoders.
const DECODE_REST: Duration = Duration::from_millis(300);
/// How long full screen's transport stays after the pointer last moved (08 §4a).
const TRANSPORT_SHOWN: Duration = Duration::from_secs(2);
const AUDIO_TITLE: &str = "Audio Edit";
/// Decoded frames a paused video keeps for its playhead (bytes), so the frame an edit brings
/// under the playhead is usually on screen at once.
const FRAME_CACHE_BYTES: usize = 64 << 20;

/// Media windows made, and files a window read again (a Save landed): [`MediaWindow::made`].
static MADE: AtomicU64 = AtomicU64::new(0);

/// The playback volume, in percent (17 §5, PL-transport: 0–100, kept for the run — across the
/// files and windows of this process): every media window's, unless a test gives one its own
/// ([`MediaWindow::volume`]).
static VOLUME: AtomicU32 = AtomicU32::new(100);
/// What one press of ↑ or ↓ changes the volume by, in percent.
const VOLUME_STEP: i64 = 5;
/// The shortest selection a playback loops (seconds, 17 §5): a shorter one plays as from
/// outside it — looping it would start the decoders again every few frames.
const SHORTEST_LOOP: f64 = 0.5;
/// PgUp / PgDn on a file without chapters: back and on by this much (seconds).
const NO_CHAPTERS_STEP: f64 = 60.0;
/// PgUp more than this far (seconds) into a chapter goes back to its start; within it, to the
/// chapter before (mpv's `chapter-seek-threshold`): pressed again while it plays, it never
/// lands on the same chapter.
const CHAPTER_BACK: f64 = 5.0;
/// What the speed's typed keys are (17 §5): `[` `]` ×0.9 / ×1.1, `{` `}` ×0.5 / ×2, `\` back to
/// 1× — and `₩`, which a Korean layout types where `\` is.
const SPEED_KEYS: [char; 6] = ['[', ']', '{', '}', '\\', '₩'];

/// The status row's word for `speed`: `speed 1.5×`, two decimals at most.
fn speed_words(speed: f64) -> String {
    let n = format!("{speed:.2}");
    format!("speed {}×", n.trim_end_matches('0').trim_end_matches('.'))
}

/// What `<` and `>` are typed as (17 §5): the folder's previous and next video or sound.
const STEP_KEYS: [char; 2] = ['<', '>'];

/// What `#` is typed as (17 §5): the next audio stream. egui has no key for it: the window sends
/// Shift+3 as its digit key with Shift and the text, a terminal the text alone.
const TRACK_KEYS: [char; 1] = ['#'];
/// `#` on a file with one audio stream, and with none (17 §5).
const ONE_AUDIO_TRACK: &str = "one audio track";
const NO_AUDIO_TRACK: &str = "no audio track";

/// The status row's words for audio stream `track` of `tracks` (17 §5): `audio 2/3`, and with
/// `named`, ` — ` its language where it has one other than `und`, else its title.
fn track_words(tracks: &[crate::ffmpeg::Track], track: usize, named: bool) -> String {
    let mut words = format!("audio {}/{}", track + 1, tracks.len());
    let t = tracks.get(track).filter(|_| named);
    let language = t
        .and_then(|t| t.language.as_deref())
        .filter(|l| *l != "und");
    if let Some(name) = language.or(t.and_then(|t| t.title.as_deref())) {
        words.push_str(" — ");
        words.push_str(name);
    }
    words
}

/// The pass's `<` / `>` (17 §5), typed ([`typed_of`]).
pub(crate) fn typed_steps(ctx: &egui::Context) -> Vec<char> {
    typed_of(ctx, &STEP_KEYS)
}

/// The pass's typed characters among `keys`, in order, each taken out of the text it came in
/// (17 §3 rule 5: punctuation is read from the text both backends send — `{` comes with Shift
/// in the window and without it in a terminal, a layout may type `[` with Option, egui has no
/// key for `<` — and what an input method commits, as the browser's keys read it). None while a
/// text field has the typing.
fn typed_of(ctx: &egui::Context, keys: &[char]) -> Vec<char> {
    if ctx.egui_wants_keyboard_input() {
        return Vec::new();
    }
    ctx.input_mut(|i| {
        let mut typed = Vec::new();
        i.events.retain_mut(|e| {
            let (egui::Event::Text(text) | egui::Event::Ime(egui::ImeEvent::Commit(text))) = e
            else {
                return true;
            };
            text.retain(|c| {
                let key = keys.contains(&c);
                if key {
                    typed.push(c);
                }
                !key
            });
            !text.is_empty()
        });
        typed
    })
}

/// A number no media window of this process had before ([`MADE`]).
fn made() -> u64 {
    MADE.fetch_add(1, SeqCst) + 1
}

/// Whether `ctx`'s passes are shown on another machine's screen: a terminal's whose screen is
/// remote (10 §8, T12) — never a window's, which has no screen.
fn on_a_remote_screen(ctx: &egui::Context) -> bool {
    super::term::screen::of(ctx).is_some_and(|s| s.remote())
}

/// The size a video shaped `shape` (its picture's shape on screen, [`Media::shape`]) is decoded
/// at in a terminal (X7-video): fitted into its region's pixels `room` (its cells × the cell's),
/// its aspect kept — square pixels, the terminal draws them as they are — never larger than its
/// shape nor wider than [`playback::MAX_DECODE_WIDTH`] (the terminal stretches it past that, as
/// the window's fit does), both sides even and at least 2.
fn decode_in(shape: Vec2, (w, h): (u32, u32)) -> (u32, u32) {
    let widest = playback::MAX_DECODE_WIDTH as f32;
    let fit = (w as f32 / shape.x)
        .min(h as f32 / shape.y)
        .min(widest / shape.x)
        .min(1.0);
    let side = |v: f32| (((v * fit).floor() as u32) & !1).max(2);
    (side(shape.x), side(shape.y))
}

/// The probed file.
#[derive(Debug, Clone)]
pub struct Media {
    pub tools: Tools,
    /// What every ffmpeg run on the file reads (see [`Input`]): probe, playback, the paused
    /// frame, the waveform, Save and Export.
    pub input: Input,
    pub duration: f64,
    /// Frame size as displayed (rotation applied), when there is a video stream. ffmpeg
    /// rotates frames before filters run, so the preview, the crop rectangle and the export's
    /// crop are all in these pixels.
    pub video: Option<(u32, u32)>,
    /// Display rotation in degrees clockwise (0, 90, 180, 270; `ffmpeg::Probe::rotation`).
    pub rotation: u32,
    pub fps: f64,
    pub has_audio: bool,
    /// The first audio track's channels (0 without audio) and sample rate.
    pub channels: u32,
    pub sample_rate: Option<u32>,
    /// What Save and Export will not keep (or keep differently), shown before either.
    pub notes: Vec<String>,
    /// ffprobe's view of the file (the streams a render maps).
    pub probe: Probe,
    /// How Save and Export render it: video or audio, the output extension, the plan; `None`
    /// when its name is not one `sopen cut` takes.
    pub plan: Option<(MediaKind, String, ExportPlan)>,
    /// The original's name (its extension is what Save must keep).
    pub name: String,
    /// The picture turned this many quarters clockwise from the file's own (VW-orient,
    /// [`Media::set_turn`]): `video`, `rotation` and `input` are the turned picture's.
    turn: u8,
}

impl Media {
    pub fn probe(local: &Path) -> Result<Self> {
        let name = local
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self::probe_as(&Input::path(local), &name)
    }

    /// `input` of the original named `name` (a saved remote file plays from a staged copy
    /// whose name is not the original's; a streamed one from a URL).
    pub fn probe_as(input: &Input, name: &str) -> Result<Self> {
        Self::probe_shown(input, name, &input.show())
    }

    /// [`Media::probe_as`] of a remote file's copy in sopen's cache: what fails is said about
    /// `shown`, the file as its owner knows it (`host:/abs`) — never about the copy's path.
    pub fn probe_shown(input: &Input, name: &str, shown: &str) -> Result<Self> {
        let tools = ffmpeg::resolve()?;
        let probe = ffmpeg::probe_input(&tools, input, shown)?;
        let mut media = Self::of_probe(tools, input, name, shown, probe)?;
        media.plan();
        Ok(media)
    }

    /// A remote file read as a stream (06 §7.4): `source` served to ffmpeg by a byte server of
    /// its own, every run on it reading the URL of its reader kind ([`ffmpeg::Served`]) — the
    /// probe, playback and the paused frame `play`, the waveform `bulk`, Save and Export
    /// `render`. An mp3 whose first frame carries a LAME `Info` tag seeks fast ([`mp3`]). The
    /// probe is held to [`ffmpeg::PROBE_LIMIT`]. Nothing is fetched to the cache: what plays is
    /// what the stream reads. `name` is the file's name (its extension is what ffmpeg sees),
    /// `shown` how it is said (`host:/abs`). How Save and Export render it is not worked out
    /// yet: the window does that ([`MediaWindow::start_planning`]).
    pub fn stream(source: Source, name: &str, shown: &str) -> Result<Self> {
        Self::stream_until(source, name, shown, &AtomicBool::new(false))
    }

    /// [`Media::stream`] that its caller can stop: `stop` is looked at before the setup, by an
    /// mp3's tag read while it waits on the stream ([`seeks_fast`]), before ffprobe is started
    /// (none is, then) and while it runs ([`ffmpeg::probe_timed`]: it is killed and reaped), and
    /// the open fails as [`crate::remote::Cancelled`] — an Esc during the open waits out
    /// neither a stalled stream nor [`ffmpeg::PROBE_LIMIT`]. An empty file is said to be one:
    /// there is nothing to probe, and the byte server has no range to serve.
    pub fn stream_until(
        source: Source,
        name: &str,
        shown: &str,
        stop: &AtomicBool,
    ) -> Result<Self> {
        if source.size() == 0 {
            bail!("{shown} is empty (0 bytes): nothing to play");
        }
        Self::stream_with(&ffmpeg::resolve()?, source, name, shown, stop)
    }

    /// [`Media::stream_until`] with the tools given (tests: a stand-in `ffprobe`).
    fn stream_with(
        tools: &Tools,
        source: Source,
        name: &str,
        shown: &str,
        stop: &AtomicBool,
    ) -> Result<Self> {
        if stop.load(SeqCst) {
            bail!(crate::remote::Cancelled);
        }
        let fastseek = seeks_fast(&source, name, stop)?;
        let served = ffmpeg::Served::start(source, name, shown, fastseek)?;
        Self::served_until(tools, served, name, shown, &|| stop.load(SeqCst))
    }

    /// [`Media::stream`] through a server already started.
    #[cfg(test)]
    fn served(tools: &Tools, served: Arc<ffmpeg::Served>, name: &str, shown: &str) -> Result<Self> {
        Self::served_until(tools, served, name, shown, &|| false)
    }

    /// [`Media::served`] that `stop` stops ([`Media::stream_until`]).
    fn served_until(
        tools: &Tools,
        served: Arc<ffmpeg::Served>,
        name: &str,
        shown: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let input = served.input(Kind::Play);
        let limit = ffmpeg::PROBE_LIMIT;
        let probe = ffmpeg::probe_timed(tools, &input, shown, limit, &Instant::now, stop)?;
        let media = Self::of_probe(tools.clone(), &input, name, shown, probe)?;
        // `play` connections read ahead by the file's own rate from here (06 §4).
        let size = served.source().size() as f64;
        served
            .server()
            .set_rate((size / media.duration.max(1e-3)) as u64);
        Ok(media)
    }

    /// The file as ffprobe sees it, with no word yet on how Save and Export render it: what a
    /// window opens with (it works that out itself, off its frames: [`Planning`]).
    /// `shown` is how the file is named in what is said ([`Media::probe_shown`]).
    fn unplanned(tools: &Tools, input: &Input, name: &str, shown: &str) -> Result<Self> {
        let probe = ffmpeg::probe_input(tools, input, shown)?;
        Self::of_probe(tools.clone(), input, name, shown, probe)
    }

    /// The file as `probe` (ffprobe's view of `input`, the original named `name`) describes it,
    /// with no word yet on how Save and Export render it ([`Media::plan`]).
    fn of_probe(
        tools: Tools,
        input: &Input,
        name: &str,
        shown: &str,
        probe: Probe,
    ) -> Result<Self> {
        let duration = probe
            .duration
            .filter(|d| *d > 0.0)
            .with_context(|| format!("ffprobe reports no duration for {shown}"))?;
        if probe.video.is_none() && !probe.has_audio {
            bail!("{shown} has no audio or video stream");
        }
        Ok(Self {
            tools,
            input: input.clone(),
            duration,
            video: probe.display,
            rotation: probe.rotation,
            fps: probe.fps.unwrap_or(30.0),
            has_audio: probe.has_audio,
            channels: if probe.has_audio {
                probe.channels.unwrap_or(2)
            } else {
                0
            },
            sample_rate: probe.sample_rate,
            notes: Vec::new(),
            plan: None,
            probe,
            name: name.to_string(),
            turn: 0,
        })
    }

    /// The picture's turn from the file's own, in quarters clockwise (0–3).
    pub fn turn(&self) -> u8 {
        self.turn
    }

    /// The picture shown turned `quarters` clockwise from the file's own (VW-orient): its
    /// rotation and its size as shown are the turned picture's, and every ffmpeg run on the
    /// input — playback, the paused frame, Save's and Export's render — shows it so
    /// (`-display_rotation`, absolute, overriding the file's own; [`Input::turned`]). Turned
    /// back (0) the input is the file's again and its own matrix applies. The probe stays the
    /// file's.
    pub fn set_turn(&mut self, quarters: u8) {
        let q = quarters % 4;
        self.turn = q;
        self.rotation = (self.probe.rotation + 90 * u32::from(q)) % 360;
        self.video = self.probe.video.map(|(w, h)| match self.rotation % 180 {
            90 => (h, w),
            _ => (w, h),
        });
        let ccw = match self.rotation {
            90 => -90,
            180 => 180,
            270 => 90,
            _ => 0,
        };
        self.input = self
            .input
            .turned((q != 0).then_some((self.probe.video_index, ccw)));
    }

    /// Works out how Save and Export render the file, and what they do not keep. For a picture
    /// above 8 bits this asks ffmpeg what its H.264 encoder takes (once per ffmpeg) — a run
    /// nothing stops: never called on a frame of a window ([`MediaWindow::start_planning`]).
    fn plan(&mut self) {
        let plan = cut::plan(&self.tools, &self.probe, &self.name).ok();
        self.planned(plan);
    }

    /// [`Media::plan`] from an answer already there, running nothing: `x264` is what ffmpeg's
    /// H.264 encoder takes (`None`: not asked — the file needs no answer — or none came).
    fn plan_with(&mut self, x264: Option<&std::collections::HashSet<String>>) {
        let plan = cut::plan_with(&self.probe, &self.name, x264).ok();
        self.planned(plan);
    }

    fn planned(&mut self, plan: Option<(MediaKind, String, ExportPlan)>) {
        self.plan = plan;
        self.notes = self
            .plan
            .as_ref()
            .map(|(_, _, plan)| plan.notes.clone())
            .unwrap_or_default();
        let chapters = self.probe.chapters.len();
        if chapters > 0 {
            self.notes.push(format!(
                "{chapters} chapter{} not kept by an edited Save or Export (the edit moves them)",
                if chapters == 1 { "" } else { "s" }
            ));
        }
    }

    fn source_size(&self) -> Option<Vec2> {
        self.video.map(|(w, h)| Vec2::new(w as f32, h as f32))
    }

    fn decode_size(&self) -> Option<(u32, u32)> {
        self.video.map(|(w, h)| playback::decode_size(w, h))
    }

    /// Where timeline tick 0 is in the source (seconds): on video, the picture's offset within
    /// a frame period ([`Probe::frame_origin`]), so a cut is at a frame's own time for picture
    /// and sound alike; 0 on audio.
    pub fn origin(&self) -> f64 {
        if self.video.is_some() {
            self.probe.frame_origin()
        } else {
            0.0
        }
    }

    /// The picture's last frame (its own length, else the file's).
    pub fn last_frame(&self) -> Tick {
        let length = self.probe.video_duration.unwrap_or(self.duration);
        ((length * self.fps.max(1.0)).round() as Tick - 1).max(0)
    }

    /// Ticks per second of the edit list: frames on video, samples on audio.
    pub fn rate(&self) -> f64 {
        if self.video.is_some() {
            self.fps.max(1.0)
        } else {
            f64::from(self.sample_rate.unwrap_or(48_000))
        }
    }

    /// The source's length in ticks.
    pub fn ticks(&self) -> Tick {
        ((self.duration * self.rate()).round() as Tick).max(1)
    }

    /// A mono audio file: Mono → Stereo is offered (video gets cut and paste only, message 13).
    pub fn mono_audio(&self) -> bool {
        self.video.is_none() && self.channels == 1
    }

    /// The picture's shape on screen: its size in its own pixels, made as much wider (or
    /// narrower) as those pixels are ([`Probe::pixel_aspect`]; of a picture turned on its side,
    /// taller). Only where it is drawn: a crop is in the picture's own pixels.
    fn shape(&self) -> Option<Vec2> {
        let size = self.source_size()?;
        let Some((n, d)) = self.probe.pixel_aspect else {
            return Some(size);
        };
        let wider = n as f32 / d as f32;
        Some(if self.rotation % 180 == 90 {
            Vec2::new(size.x, size.y * wider)
        } else {
            Vec2::new(size.x * wider, size.y)
        })
    }

    /// The audio stream the waveform reads (17 §5): the first pick, its index among the audio
    /// streams — never the one `#` chose, whose waveform would read the whole file again.
    pub fn wave_track(&self) -> usize {
        self.probe.first_pick().unwrap_or(0)
    }

    /// The waveform's stream's channels (0 without audio; 2 where ffprobe gives none, as
    /// [`Media::channels`] has it) and its layout: what its lanes and the sound's line say. Not
    /// [`Media::channels`], the first stream's, which Save reads (Mono → Stereo, the plan).
    fn wave_channels(&self) -> (u32, Option<&str>) {
        match self.probe.tracks.get(self.wave_track()) {
            Some(t) => (t.channels.unwrap_or(2), t.layout.as_deref()),
            None => (self.channels, self.probe.channel_layout.as_deref()),
        }
    }

    /// The waveform's stream's sample rate, as the sound's line says it (else the first
    /// stream's, [`Media::sample_rate`], which the timeline counts in).
    fn wave_rate(&self) -> Option<u32> {
        let track = self.probe.tracks.get(self.wave_track());
        track.and_then(|t| t.rate).or(self.sample_rate)
    }

    /// The names of the waveform's lanes: `L` and `R` of a stereo sound; of a sound in more
    /// channels, its first two by their own names (ffmpeg's: every layout it knows by name
    /// begins front left, front right, but the `downmix` pair).
    fn lane_names(&self) -> [&'static str; 2] {
        match self.wave_channels() {
            (0..=2, _) => ["L", "R"],
            (_, Some("downmix")) => ["DL", "DR"],
            (_, Some(layout)) if !layout.is_empty() && !layout.contains("channels") => ["FL", "FR"],
            _ => ["1", "2"],
        }
    }

    /// Waveform lanes: one for mono, two for anything with more channels.
    fn lanes(&self) -> usize {
        match self.wave_channels().0 {
            0 => 0,
            1 => 1,
            _ => 2,
        }
    }

    /// Why Save cannot write this file back in its own format, if it cannot.
    pub fn save_block(&self) -> Option<String> {
        let ext = self
            .name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match &self.plan {
            None => Some(format!("Save cannot render {}", self.name)),
            Some((kind, out, _)) if *out != ext => Some(format!(
                "Save cannot write {} back as .{ext} ({} would not fit in it); Export writes .{out}",
                self.name,
                if *kind == MediaKind::Video {
                    "H.264 + AAC".to_string()
                } else {
                    format!("its {} sound", self.probe.audio_codec.as_deref().unwrap_or("?"))
                }
            )),
            Some(_) => None,
        }
    }

    /// The audio tracks a render carries: all, or the first for a container that holds one.
    fn tracks(&self) -> Vec<ffmpeg::Track> {
        let out = self.plan.as_ref().map_or("", |(_, ext, _)| ext.as_str());
        cut::tracks_for(&self.probe, out)
    }

    /// What Save re-encodes, for its hover text.
    fn save_encodes(&self) -> String {
        match &self.plan {
            Some((MediaKind::Video, ..)) => "re-encoded as H.264 (CRF 18) + AAC".to_string(),
            _ => format!(
                "re-encoded as {}",
                self.probe
                    .audio_codec
                    .as_deref()
                    .unwrap_or("the same codec")
            ),
        }
    }
}

/// Whether the file `name` read through `source` gets `-fflags +fastseek` on its `play` input
/// (06 §7.4): an mp3 whose first frame carries a LAME `Info` tag, read through a `play`
/// reader. Every other file seeks exactly.
///
/// `cancel` ends the tag read, waiting on the stream or not, as [`crate::remote::Cancelled`].
fn seeks_fast(source: &Source, name: &str, cancel: &AtomicBool) -> Result<bool> {
    if !cut::stem_ext(name).1.eq_ignore_ascii_case("mp3") {
        return Ok(false);
    }
    let mut reader = source.reader(ReaderKind::Media { bytes_per_s: 0 });
    Ok(mp3::info_tag(&mut reader, cancel)?)
}

/// `m:ss.cc` (or `h:mm:ss.cc`).
pub fn clock_text(secs: f64) -> String {
    let cs = (secs.max(0.0) * 100.0).round() as u64;
    let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{c:02}")
    } else {
        format!("{m}:{s:02}.{c:02}")
    }
}

/// The transport's clock line, as wide for any playhead and markers as for the clip's end: a
/// line that grew while playing (9:59.99 → 10:00.00) would jump, and on a narrow window be cut
/// at a different place.
fn transport_text(marks: &Marks, duration: f64) -> String {
    let (in_s, out_s) = marks.range(duration);
    let w = clock_text(duration).len();
    let dw = format!("{duration:.2}").len();
    format!(
        "{:>w$} / {}  ·  In {:>w$}  Out {:>w$}  ({:>dw$.2} s)",
        clock_text(marks.t),
        clock_text(duration),
        clock_text(in_s),
        clock_text(out_s),
        (out_s - in_s).max(0.0)
    )
}

/// One row of cells over `ui`'s room holding `parts` in order, `·` between them, each in its
/// colour on the body's (X7-video's status row): as much as fits from the start, the part that
/// does not cut with "…" — as one status line is cut (`chrome::status_cells`).
fn parts_row(ui: &mut egui::Ui, parts: &[(String, Color32)]) {
    use super::cells::{self, Buffer, Grid, Pen};
    let p = super::chrome::PALETTE;
    let wide = cells::ambiguous_wide(ui.ctx());
    let grid = Grid::over(ui.max_rect());
    let mut buf = Buffer::empty(grid.all());
    cells::fill(&mut buf, grid.all(), Pen::new(p.text, p.back));
    let (mut x, mut left) = (1u16, usize::from(grid.cols).saturating_sub(2));
    'parts: for (k, (text, colour)) in parts.iter().enumerate() {
        // A line break or a tab is a blank: the row is one line.
        let text: String = (text.chars())
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let between = if k == 0 { "" } else { " · " };
        for (piece, ink) in [(between, p.text), (text.as_str(), *colour)] {
            let piece = cells::shown_in(piece, wide);
            if piece.is_empty() {
                continue;
            }
            let shown = cells::fit_start_in(&piece, left, wide);
            let took = cells::put_in(&mut buf, x, 0, &shown, left, Pen::new(ink, p.back), wide);
            (x, left) = (x + took as u16, left - took.min(left));
            if shown != piece || left == 0 {
                break 'parts;
            }
        }
    }
    cells::paint(
        &ui.painter_at(grid.rect(grid.all())),
        grid.origin,
        &buf,
        None,
    );
}

/// How long one paused frame may take to find — the seek, the look past its slot, the read
/// back, all together: then its ffmpeg is stopped and there is no frame here.
const SCRUB_BUDGET: Duration = Duration::from_secs(5);

/// How far past a paused frame's slot its decode reads before it says there is no picture
/// there (a picture further on is another slot's).
const LOOK_PAST_S: f64 = 3.0;

/// The ffmpeg run that reads pictures of `input` from `span` seconds of it starting at `from`,
/// as raw RGBA of `size` on its stdout: the first one (`before` `None`), or every one earlier
/// than `before` seconds after `from` (the last of them is the latest picture there). Not
/// started. The paused frame's decode, and a preview's one frame ([`preview`]).
fn frame_command(
    tools: &Tools,
    input: &Input,
    (from, span): (f64, f64),
    (w, h): (u32, u32),
    before: Option<f64>,
) -> std::process::Command {
    let mut cmd = std::process::Command::new(&tools.ffmpeg);
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-ss"])
        .arg(format!("{from:.6}"))
        .arg("-t")
        .arg(format!("{span:.6}"))
        .args(input.args())
        .args(["-an", "-sn", "-vf"]);
    match before {
        None => {
            cmd.arg(format!("scale={w}:{h},format=rgba"))
                .args(["-frames:v", "1"]);
        }
        // Only pictures from inside the slot's two seconds (times from `from`), each once, on
        // the file's own clock (no two collide on a coarser one).
        Some(before) => {
            cmd.arg(format!(
                "select='lt(t\\,{before:.6})',scale={w}:{h},format=rgba"
            ))
            .args(["-fps_mode", "passthrough", "-enc_time_base:v", "demux"]);
        }
    }
    cmd.args(["-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    cmd
}

/// Where the decode of source frame `key` starts and where its slot ends, in source seconds:
/// half a frame early, as Save renders a cut.
fn frame_slot(origin: f64, fps: f64, key: Tick) -> (f64, f64) {
    (
        (origin + key as f64 / fps - 0.5 / fps).max(0.0),
        origin + (key as f64 + 0.5) / fps,
    )
}

/// Why a paused frame's decode gave no picture.
enum Miss {
    /// Nothing there (or ffmpeg could not run): what to say.
    Nothing(String),
    /// The frame's work budget ran out; its ffmpeg was stopped.
    Spent,
}

/// A request: its number, timeline time and source frame.
type Ask = (u64, f64, Tick);
/// The frame asked for next (the latest request wins).
type Request = Arc<(Mutex<Option<Ask>>, Condvar)>;
/// Decoded frames kept, by source frame, oldest first.
type Kept = Arc<Mutex<VecDeque<(Tick, Arc<Vec<u8>>)>>>;
/// The waveform's columns, per lane, for (timeline revision, peaks version, columns, lanes).
type Columns = Option<((u64, u64, usize, usize), Vec<Vec<[f32; 2]>>)>;

/// One-frame decodes for a paused playhead (the latest request wins), with the last frames
/// kept by source frame: an edit that brings a frame already seen under the playhead shows it
/// at once.
struct Scrubber {
    req: Request,
    /// The request being decoded; changed only with `req` held.
    running: Arc<Mutex<Option<Ask>>>,
    result: Arc<Mutex<Reply>>,
    /// The requests made so far: the last one's number.
    asked: AtomicU64,
    quit: Arc<AtomicBool>,
    cache: Kept,
    #[cfg(test)]
    gate: Arc<ScrubGate>,
}

/// Tests: while `on`, a decode that has ended waits before it answers, its request still the
/// running one; `at`: one does.
#[cfg(test)]
#[derive(Default)]
struct ScrubGate {
    on: AtomicBool,
    at: AtomicBool,
}

#[cfg(test)]
impl ScrubGate {
    fn pass(&self, quit: &AtomicBool) {
        while self.on.load(SeqCst) && !quit.load(SeqCst) {
            self.at.store(true, SeqCst);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.at.store(false, SeqCst);
    }
}

/// A paused frame: timeline time `t`, source frame `key`.
struct Scrubbed {
    t: f64,
    key: Tick,
    rgba: Arc<Vec<u8>>,
}

/// The answer for the window to take, to the latest request answered so far. A decode that
/// ends after the playhead has moved on (a drag) is still shown until the later frame comes,
/// but never once a later request has been answered (a kept frame answers at once, while a
/// decode runs): its frame, at a time the playhead has left, would stay on screen, with nothing
/// to ask again.
#[derive(Default)]
struct Reply {
    /// The number of the latest request answered (0: none yet).
    of: u64,
    frame: Option<Result<Scrubbed, String>>,
    /// The stream's connection ([`Source::session`]) when the last decode answered began: what a
    /// failure is judged by. The request it answers may be a later one, made on another.
    began: Option<u64>,
}

impl Reply {
    /// `frame` as the answer to request `n`, unless a later request is answered already.
    fn give(&mut self, n: u64, frame: Result<Scrubbed, String>) -> bool {
        if n <= self.of {
            return false;
        }
        self.of = n;
        self.frame = Some(frame);
        true
    }

    /// [`Reply::give`] of a decode that began on the stream's connection `began`.
    fn give_from(&mut self, began: Option<u64>, n: u64, frame: Result<Scrubbed, String>) -> bool {
        let given = self.give(n, frame);
        if given {
            self.began = began;
        }
        given
    }

    /// The answer not taken yet.
    fn take(&mut self) -> Option<Result<Scrubbed, String>> {
        self.frame.take()
    }

    /// No answer to request `n` or one before it: none waiting, none to come.
    fn drop_up_to(&mut self, n: u64) {
        self.of = self.of.max(n);
        self.frame = None;
    }
}

impl Scrubber {
    #[cfg(test)]
    fn start(media: &Media, ctx: egui::Context) -> Option<Self> {
        Self::start_with(media, ctx, SCRUB_BUDGET)
    }

    /// [`Scrubber::start`] with `budget` for each frame (tests shorten it).
    #[cfg(test)]
    fn start_with(media: &Media, ctx: egui::Context, budget: Duration) -> Option<Self> {
        Self::start_seeded(media, ctx, budget, None)
    }

    /// [`Scrubber::start_with`], a frame already kept (`seed`: its source frame and picture — a
    /// preview decoded it, 02 §4.4): asked for, it shows at once, with no decode.
    #[cfg(test)]
    fn start_seeded(
        media: &Media,
        ctx: egui::Context,
        budget: Duration,
        seed: Option<(Tick, Arc<Vec<u8>>)>,
    ) -> Option<Self> {
        Self::start_sized(media, media.decode_size()?, ctx, budget, seed)
    }

    /// [`Scrubber::start_seeded`] decoding at `(w, h)` (08 §4a: the size the frame is shown at,
    /// full screen or zoomed); `seed` must be a frame of that size.
    fn start_sized(
        media: &Media,
        (w, h): (u32, u32),
        ctx: egui::Context,
        budget: Duration,
        seed: Option<(Tick, Arc<Vec<u8>>)>,
    ) -> Option<Self> {
        media.video?;
        let req: Request = Arc::default();
        let running: Arc<Mutex<Option<Ask>>> = Arc::default();
        let result: Arc<Mutex<Reply>> = Arc::default();
        let quit = Arc::new(AtomicBool::new(false));
        let cache: Kept = Arc::new(Mutex::new(seed.into_iter().collect()));
        let (rq, run, res, q) = (req.clone(), running.clone(), result.clone(), quit.clone());
        let store = cache.clone();
        #[cfg(test)]
        let gate = Arc::<ScrubGate>::default();
        #[cfg(test)]
        let held = gate.clone();
        let (tools, path, fps) = (media.tools.clone(), media.input.clone(), media.fps.max(1.0));
        let origin = media.origin();
        let last_frame = media.last_frame();
        let keep = (FRAME_CACHE_BYTES / (w * h * 4) as usize).max(2);
        std::thread::spawn(move || loop {
            let key = {
                let mut g = rq.0.lock().unwrap();
                while g.is_none() && !q.load(SeqCst) {
                    g = rq.1.wait(g).unwrap();
                }
                if q.load(SeqCst) {
                    return;
                }
                let ask = g.take().expect("checked");
                *run.lock().unwrap() = Some(ask);
                ask.2
            };
            let began = path.served().and_then(|s| s.source().session());
            // Half a frame early, as Save renders a cut: the frame shown is frame `key` (keys
            // are clamped to the picture's last frame where they are made, [`MediaWindow::
            // frame_at`]). If nothing comes from there and the slot is past the picture's last
            // start (the last frame, or any slot with no picture after it: a last frame stamped
            // a little early, or held long), the latest picture of the two seconds before the
            // end of its slot is the one — as the frame grid puts there. Anywhere else, nothing
            // is no frame. Each decode reads a bounded stretch of the input, and all of them
            // together have `budget`.
            let (at, slot_end) = frame_slot(origin, fps, key);
            let deadline = Instant::now() + budget;
            let no_frame =
                || Miss::Nothing(format!("no frame at {}", clock_text(key as f64 / fps)));
            // From `from`, `span` seconds of input: its first picture (`one`), or the latest one
            // before the slot's end.
            let grab = |from: f64, span: f64, one: bool| -> Result<Vec<u8>, Miss> {
                if Instant::now() >= deadline {
                    return Err(Miss::Spent);
                }
                let before = (!one).then_some(slot_end - from);
                // A remote file's frame read through a stream cut short is no frame: it says
                // the Source's state (06 §7.4).
                let cuts = path.cuts();
                let mut cmd = frame_command(&tools, &path, (from, span), (w, h), before);
                cmd.stderr(Stdio::null());
                let mut child = ffmpeg::spawn(&mut cmd).map_err(|e| {
                    Miss::Nothing(format!("cannot run {}: {e}", tools.ffmpeg.display()))
                })?;
                let mut out = child.stdout.take().expect("piped");
                // Stopped at the deadline from here, its output then ending; killed and reaped
                // below however the read ended.
                let child = Arc::new(Mutex::new(child));
                let spent = Arc::new(AtomicBool::new(false));
                let (stop, stopped) = std::sync::mpsc::channel::<()>();
                let killer = {
                    let (child, spent) = (child.clone(), spent.clone());
                    let left = deadline.saturating_duration_since(Instant::now());
                    std::thread::spawn(move || {
                        if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                            stopped.recv_timeout(left)
                        {
                            spent.store(true, SeqCst);
                            let _ = child.lock().unwrap().kill();
                        }
                    })
                };
                use std::io::Read;
                let mut last: Option<Vec<u8>> = None;
                loop {
                    let mut rgba = vec![0u8; (w * h * 4) as usize];
                    if out.read_exact(&mut rgba).is_err() {
                        break;
                    }
                    last = Some(rgba);
                    if one {
                        break;
                    }
                }
                drop(stop);
                let _ = killer.join();
                let mut child = child.lock().unwrap();
                let _ = child.kill();
                let _ = child.wait();
                if let Some(why) = path.cut_since(cuts) {
                    return Err(Miss::Nothing(why));
                }
                match last {
                    // The first picture is the one, however close to the deadline it came.
                    Some(rgba) if one => Ok(rgba),
                    // Stopped mid-read: the latest picture read may not be the latest there.
                    _ if spent.load(SeqCst) => Err(Miss::Spent),
                    Some(rgba) => Ok(rgba),
                    None => Err(no_frame()),
                }
            };
            let n;
            let frame = {
                let read = grab(at, slot_end - at + LOOK_PAST_S, true).or_else(|e| {
                    if matches!(e, Miss::Spent) {
                        return Err(e);
                    }
                    // Past the picture's last start only if nothing comes after the slot
                    // either; a picture there makes this a frame that failed to decode.
                    if key < last_frame {
                        match grab(slot_end, LOOK_PAST_S, true) {
                            Ok(_) => return Err(e),
                            Err(Miss::Spent) => return Err(Miss::Spent),
                            Err(Miss::Nothing(_)) => {}
                        }
                    }
                    let from = (at - 2.0).max(0.0);
                    grab(from, slot_end - from, false)
                });
                #[cfg(test)]
                held.pass(&q);
                // The request it answers: the latest one for this frame (one asked while it ran
                // took it over). Its picture is kept in the same step, so a request sees this
                // decode running or its frame kept, never neither.
                let _asks = rq.0.lock().unwrap();
                let t;
                (n, t, _) = run.lock().unwrap().take().expect("set when taken");
                read.map(|rgba| {
                    let rgba = Arc::new(rgba);
                    let mut c = store.lock().unwrap();
                    c.retain(|(k, _)| *k != key);
                    c.push_back((key, rgba.clone()));
                    while c.len() > keep {
                        c.pop_front();
                    }
                    Scrubbed { t, key, rgba }
                })
                .map_err(|miss| match miss {
                    Miss::Nothing(why) => why,
                    Miss::Spent => format!(
                        "no frame here: finding it took longer than {} s",
                        budget.as_secs_f64()
                    ),
                })
            };
            if res.lock().unwrap().give_from(began, n, frame) {
                ctx.request_repaint();
            }
        });
        Some(Self {
            req,
            running,
            result,
            asked: AtomicU64::new(0),
            quit,
            cache,
            #[cfg(test)]
            gate,
        })
    }

    /// The frame of source frame `key` for timeline time `t`: from the kept frames at once, by
    /// the decode of that frame already running (a drag's release asks again for the frame its
    /// last move asked for), or decoded.
    fn request(&self, t: f64, key: Tick) {
        let n = self.asked.fetch_add(1, SeqCst) + 1;
        let mut next = self.req.0.lock().unwrap();
        let hit = self
            .cache
            .lock()
            .unwrap()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, f)| f.clone());
        if let Some(rgba) = hit {
            *next = None;
            drop(next);
            self.result
                .lock()
                .unwrap()
                .give(n, Ok(Scrubbed { t, key, rgba }));
            return;
        }
        match self.running.lock().unwrap().as_mut() {
            Some(ask) if ask.2 == key => {
                *ask = (n, t, key);
                *next = None;
            }
            _ => {
                *next = Some((n, t, key));
                self.req.1.notify_one();
            }
        }
    }

    /// Playback started: nothing asked before it is shown — the player draws the frames, and a
    /// decode still running would otherwise be taken when playback ends, a frame of where it
    /// started.
    fn supersede(&self) {
        *self.req.0.lock().unwrap() = None;
        self.result
            .lock()
            .unwrap()
            .drop_up_to(self.asked.load(SeqCst));
    }
}

impl Drop for Scrubber {
    fn drop(&mut self) {
        self.quit.store(true, SeqCst);
        self.req.1.notify_one();
    }
}

/// The waveform's lanes (`columns`: per lane, each column's min and max) drawn over `rect`, one
/// under the other; two lanes are named `L` and `R`.
fn paint_wave(
    painter: &egui::Painter,
    rect: Rect,
    columns: &[Vec<[f32; 2]>],
    names: [&str; 2],
    font: &egui::FontId,
) {
    let p = super::chrome::PALETTE;
    let lanes = columns.len().max(1);
    let lane_h = rect.height() / lanes as f32;
    for (lane, column) in columns.iter().enumerate() {
        let top = rect.top() + lane as f32 * lane_h;
        let mid = top + lane_h / 2.0;
        let amp = lane_h * 0.45;
        let n = column.len() as f32;
        for (k, [lo, hi]) in column.iter().enumerate() {
            let x = rect.left() + (k as f32 + 0.5) / n * rect.width();
            painter.line_segment(
                [Pos2::new(x, mid - hi * amp), Pos2::new(x, mid - lo * amp)],
                Stroke::new(1.0, p.wave),
            );
        }
        if lanes == 2 {
            painter.text(
                Pos2::new(rect.left() + 3.0, top + 2.0),
                egui::Align2::LEFT_TOP,
                names[lane.min(1)],
                font.clone(),
                p.dim,
            );
        }
    }
}

/// `10 minutes`, `1 minute`, `2 s`: how much of a sound a preview's waveform covers.
fn span_text(secs: f64) -> String {
    let whole = secs.round() as u64;
    match (whole / 60, whole % 60) {
        (1, 0) => "1 minute".to_string(),
        (minutes, 0) if minutes > 1 => format!("{minutes} minutes"),
        _ if secs.fract() == 0.0 => format!("{whole} s"),
        _ => format!("{secs:.1} s"),
    }
}

/// The playhead and the selection (In / Out), in timeline seconds.
#[derive(Debug, Clone, Default)]
struct Marks {
    t: f64,
    in_s: Option<f64>,
    out_s: Option<f64>,
}

impl Marks {
    fn range(&self, duration: f64) -> (f64, f64) {
        (self.in_s.unwrap_or(0.0), self.out_s.unwrap_or(duration))
    }

    fn selected(&self) -> bool {
        self.in_s.is_some() || self.out_s.is_some()
    }

    fn clear(&mut self) {
        self.in_s = None;
        self.out_s = None;
    }
}

/// The export of a timeline's `[in, out]` (`spec`, already that stretch) as a new sibling of
/// the original. Returns the new file's printed path (`host:/dir/name`) and what it did not
/// keep.
pub fn export_edit(
    origin: &mut Origin,
    media: &Media,
    spec: &EditSpec,
    range: (f64, f64),
    work_root: &Path,
    progress: &mut dyn FnMut(f64),
    stop: &cut::Stop,
) -> Result<(String, Vec<String>)> {
    let (dir, name) = origin.parent();
    if stop.cancelled() {
        bail!(crate::remote::Cancelled);
    }
    let fs = origin.fs()?;
    let published = cut::render_and_publish(
        fs,
        &media.tools,
        &media.input,
        &dir,
        &name,
        spec,
        range,
        work_root,
        progress,
        stop,
    )?;
    let path = origin.show(&crate::remote::join(&dir, &published.name));
    Ok((path, published.notes))
}

/// What an export cancelled in time says (06 §7.4): nothing of it is anywhere.
const EXPORT_CANCELLED: &str = "export cancelled: nothing was published";

/// A failed export, in one line. An upload that got no reply is "outcome unknown — check
/// <path>" (the sibling may exist), never "export failed"; a cancelled one says so.
fn export_error(e: &anyhow::Error) -> anyhow::Error {
    if crate::remote::is_cancelled(e) {
        return anyhow::anyhow!(EXPORT_CANCELLED);
    }
    match crate::remote::outcome_unknown(e) {
        Some(unknown) => anyhow::anyhow!("export: {unknown} (cause: {})", e.root_cause()),
        None => anyhow::anyhow!("export failed: {e:#}"),
    }
}

/// The render of timeline `[a, b)` of `media` edited as `timeline`, cropped by `crop`.
fn edit_spec(
    media: &Media,
    timeline: &Timeline,
    (a, b): (Tick, Tick),
    crop: Option<[u32; 4]>,
) -> EditSpec {
    let video = media.video.is_some();
    let clips = timeline::extract(timeline.clips(), a, b);
    EditSpec {
        spans: clips
            .iter()
            .map(|c| {
                Span::of(
                    media.origin() + timeline.secs(c.start),
                    timeline.secs(c.len()),
                )
            })
            .collect(),
        fps: video.then_some(media.fps),
        stereo: timeline.stereo(),
        crop: crop
            .filter(|_| video)
            .map(|[x, y, w, h]| CropRect { x, y, w, h }),
        tracks: media.tracks(),
    }
}

/// What an Export does: the render of the timeline's In–Out (the whole timeline without a
/// selection) and the crop, on any thread — edited or not, the same render as Save
/// ([`crate::cut::render_and_publish`]), reading the one [`Input`].
struct ExportWork {
    spec: EditSpec,
    range: (f64, f64),
}

impl ExportWork {
    fn new(media: &Media, timeline: &Timeline, marks: &Marks, crop: Option<[u32; 4]>) -> Self {
        let (in_s, out_s) = marks.range(timeline.secs(timeline.len()));
        let (a, b) = (timeline.tick(in_s), timeline.tick(out_s));
        let (a, b) = (a.clamp(0, timeline.len()), b.clamp(0, timeline.len()));
        Self {
            spec: edit_spec(media, timeline, (a, b), crop),
            range: (timeline.secs(a), timeline.secs(b)),
        }
    }

    fn range(&self) -> (f64, f64) {
        self.range
    }

    fn crop(&self) -> Option<CropRect> {
        self.spec.crop
    }

    fn run(
        &self,
        origin: &mut Origin,
        media: &Media,
        work: &Path,
        progress: &mut dyn FnMut(f64),
        stop: &cut::Stop,
    ) -> Result<(String, Vec<String>)> {
        let (a, b) = self.range;
        if b <= a || self.spec.spans.is_empty() {
            bail!(
                "Out ({}) must be after In ({})",
                clock_text(b),
                clock_text(a)
            );
        }
        export_edit(origin, media, &self.spec, (a, b), work, progress, stop)
    }
}

/// `rect` (`[x, y, w, h]` in a picture `width` × `height`) on the same pixels once the picture is
/// turned `quarters` quarters clockwise (VW-orient): a pixel (px, py) is then at
/// (height − 1 − py, px), and so on round.
fn turned_rect([x, y, w, h]: [u32; 4], (width, height): (u32, u32), quarters: u8) -> [u32; 4] {
    match quarters % 4 {
        0 => [x, y, w, h],
        1 => [height - y - h, x, h, w],
        2 => [width - x - w, height - y - h, w, h],
        _ => [y, width - x - w, h, w],
    }
}

/// Why the picture cannot be turned here, if it cannot (VW-orient) — `R` / `L` and the hook's
/// `op=r|l` alike: an ffmpeg before 6 has no `-display_rotation` to show it with, and a matrix
/// that mirrors the picture would lose its mirror to a turn's absolute rotation — refused,
/// never dropped.
fn turn_refusal(media: &Media) -> Option<String> {
    if let Some(major) = ffmpeg::major_version(&media.tools).filter(|m| *m < 6) {
        return Some(format!(
            "this ffmpeg ({major}) cannot show a turned picture — ffmpeg 6 or later can"
        ));
    }
    media
        .probe
        .mirrored
        .then(|| "this video's display matrix also mirrors it, which a turn would drop".into())
}

/// The receipt hook's edits (`clips=`, `stereo=1`, `op=r|l`) on a fresh timeline.
fn apply_state(timeline: &mut Timeline, media: &Media, hooks: &Hooks) -> Result<()> {
    let state = &hooks.state;
    // `op=r` / `op=l`: a turn, as `R` / `L` (VW-orient) — a video's picture only.
    for op in &state.ops {
        let quarters = match op {
            super::Op::TurnRight => 1,
            super::Op::TurnLeft => 3,
            super::Op::Crop | super::Op::Pixelize => {
                bail!("SOPEN_STATE op crop and pixelize apply to images; media turns (r, l)")
            }
        };
        if media.video.is_none() {
            bail!("SOPEN_STATE op r / l: the file has no picture to turn");
        }
        if let Some(why) = turn_refusal(media) {
            bail!("SOPEN_STATE op r / l: {why}");
        }
        timeline.set_turn(timeline.turn() + quarters, View::default());
    }
    if !state.clips.is_empty() {
        let clips = state
            .clips
            .iter()
            .map(|&(a, b)| Clip {
                start: timeline.tick(a),
                end: timeline.tick(b),
            })
            .collect();
        if !timeline.set_clips(clips, View::default()) && !timeline.is_identity() {
            bail!("SOPEN_STATE clips: nothing inside the file");
        }
    }
    if state.stereo {
        if !media.mono_audio() {
            bail!("SOPEN_STATE stereo=1: the file is not mono audio");
        }
        timeline.set_stereo(true, View::default());
    }
    Ok(())
}

/// Opens the media file: the window, or the windowless `SOPEN_AUTOEXPORT` / `SOPEN_AUTOSAVE`
/// run. `notices` (where earlier copies' unsaved edits went) are shown whole in the window's
/// rows. `state`: sopen's state folder, where the file's place is kept (17 §5's resume). A file
/// on this machine walks its folder with `<` / `>` (17 §5), and its last Esc opens the browser
/// there through `folder` (M40-esc).
pub fn open(
    origin: Origin,
    local: &Path,
    cache: &Path,
    state: &Path,
    hooks: &Hooks,
    notices: Vec<String>,
    folder: Option<super::image::walk::Folder>,
) -> Result<Outcome> {
    let (_, name) = origin.parent();
    sweep(cache);
    // The file as its owner knows it: `local` may be its copy in sopen's cache.
    let shown = origin.display();
    let media = Media::unplanned(&ffmpeg::resolve()?, &Input::path(local), &name, &shown)?;
    let fresh = Fresh::new(Some(state.to_path_buf()), hooks);
    let walk = (origin.is_local()).then(|| {
        super::image::walk::Walk::local_media(cache.to_path_buf(), hooks.clone())
            .with_folder(folder)
    });
    open_media(origin, media, cache, hooks, notices, (fresh, walk))
}

/// [`open`] for a remote file read through `source` (06 §7.4, [`Media::stream`]): nothing is
/// fetched first. The route that opens a remote video or sound as a stream calls this, as
/// [`embed_stream`] for a window the file browser hosts. Save renders from the stream's
/// `render` URL and keeps the original as a hard link beside it (07 §5.3, §9). `walk`: how `<` /
/// `>` reach the file's folder on its host (17 §5).
pub fn open_stream(
    origin: Origin,
    source: Source,
    cache: &Path,
    state: &Path,
    hooks: &Hooks,
    walk: Option<super::image::walk::Walk>,
) -> Result<Outcome> {
    let (_, name) = origin.parent();
    sweep(cache);
    let media = Media::stream(source, &name, &origin.display())?;
    let fresh = Fresh::new(Some(state.to_path_buf()), hooks);
    open_media(origin, media, cache, hooks, Vec::new(), (fresh, walk))
}

/// What every media window of its own is given besides its file — the first and each one `<` /
/// `>` or a drop opens in it (17 §5): where its sound goes, where the volume is kept, the state
/// folder its place is kept in and whether a hook drives the run.
#[derive(Clone)]
pub struct Fresh {
    sink: Sink,
    volume: &'static AtomicU32,
    resume_dir: Option<PathBuf>,
    scripted: bool,
}

impl Fresh {
    /// A window of its own as `sopen` opens it: the output device, the run's volume, its place
    /// kept in `state` — not under `SOPEN_STATE`'s `t=`, whose place is the state's — and
    /// `hooks` saying whether the run is scripted.
    pub fn new(state: Option<PathBuf>, hooks: &Hooks) -> Self {
        Fresh {
            sink: Sink::Device,
            volume: &VOLUME,
            resume_dir: state.filter(|_| hooks.state.t.is_none()),
            scripted: hooks.scripted(),
        }
    }

    /// Tests: a window's sound to `sink`, the volume kept in `volume`.
    #[cfg(test)]
    pub(crate) fn with(sink: Sink, volume: &'static AtomicU32, state: Option<PathBuf>) -> Self {
        Fresh {
            sink,
            volume,
            resume_dir: state,
            scripted: false,
        }
    }

    fn give(&self, window: &mut MediaWindow) {
        window.sink = self.sink;
        window.volume = self.volume;
        window.resume_dir = self.resume_dir.clone();
        window.scripted = self.scripted;
    }
}

/// A local video or sound at `abs` for a walk's step (17 §5), probed on its worker: its origin
/// on this machine and the probe.
pub(crate) fn read_local(abs: &str) -> Result<(Origin, Media)> {
    use crate::remote::RemoteFs as _;
    let mut fs = crate::remote::LocalFs::new();
    let at = fs.stat(abs)?;
    let name = crate::remote::split_parent(abs).1.to_string();
    let media = Media::unplanned(
        &ffmpeg::resolve()?,
        &Input::path(Path::new(abs)),
        &name,
        abs,
    )?;
    Ok((
        Origin::new(Box::new(fs), None, None, abs.to_string(), at),
        media,
    ))
}

/// A remote video or sound at `abs` on `label`'s host for a walk's step (17 §5): a stream of its
/// own on a connection `dial` makes, probed through its byte server (06 §7.4) — read where it
/// is, nothing fetched.
pub(crate) fn read_remote(
    dial: &super::browser::Connect,
    label: &str,
    abs: &str,
) -> Result<(Origin, Media)> {
    let kind = crate::kind::by_extension(abs).unwrap_or(crate::kind::Kind::Video);
    let opened = super::streamed::standalone(dial()?, label, abs, kind, 0, dial.clone())?;
    let super::streamed::Standalone::Media { origin, source } = opened else {
        bail!("not a video or a sound");
    };
    let name = crate::remote::split_parent(abs).1.to_string();
    let media = Media::stream(source, &name, &origin.display())?;
    Ok((origin, media))
}

/// The window of a video or a sound a walk's step read ([`read_local`], [`read_remote`]), made
/// on the frame as [`open`] makes it, given `fresh`, with how its writes end.
pub(crate) fn walked(
    origin: Origin,
    media: Media,
    cache: &Path,
    fresh: &Fresh,
) -> super::image::walk::Opened {
    let title = origin.display();
    let mut window = hosted_window(origin, media, cache, Vec::new());
    window.unplanned = true;
    fresh.give(&mut window);
    let mut settle = window.settle_after();
    // A file a step reached that cannot be shown after all is said in place (08 §4a,
    // `walk::Walking`): its failure is not the run's.
    let settle = Box::new(move |wait| {
        settle(wait).map(|outcome| Outcome {
            failed: None,
            ..outcome
        })
    });
    super::image::walk::Opened {
        window: Box::new(window),
        title,
        settle,
    }
}

/// The window (or the windowless `SOPEN_AUTOEXPORT` / `SOPEN_AUTOSAVE` run) for `media`, probed
/// and not planned yet: walking its folder with `<` / `>` where a walk is given, each window
/// given `fresh`.
fn open_media(
    origin: Origin,
    mut media: Media,
    cache: &Path,
    hooks: &Hooks,
    notices: Vec<String>,
    (fresh, walk): (Fresh, Option<super::image::walk::Walk>),
) -> Result<Outcome> {
    // A window works out how Save and Export render the file itself, off its frames (02 §6:
    // for a video above 8 bits that asks ffmpeg); the windowless runs need it now.
    if hooks.autosave || hooks.autoexport {
        media.plan();
    }
    let state = &hooks.state;
    let mut timeline = Timeline::new(media.rate(), media.ticks());
    apply_state(&mut timeline, &media, hooks)?;
    // The state's turn shown, saved and exported (VW-orient): its rectangle is in the turned
    // picture's pixels.
    media.set_turn(timeline.turn());
    let length = timeline.secs(timeline.len());
    let marks = Marks {
        t: state.t.unwrap_or(0.0).clamp(0.0, length),
        in_s: state.in_s,
        out_s: state.out_s,
    };
    let mut sel = Selection::default();
    if let (Some(r), Some(_)) = (state.rect, media.video) {
        sel.set(r);
    }
    let work_root = crate::cache::exports_root(cache);
    let mut file = MediaFile::new(origin, cache);
    if hooks.autosave {
        file.hash_in_background();
        if let Some(folder) = save_as_hook() {
            return autosave_as(&file, media, &timeline, &work_root, &folder);
        }
        return autosave(&mut file, &media, &timeline, &marks, &work_root, hooks);
    }
    if hooks.autoexport {
        let crop = media.source_size().and_then(|b| sel.pixels(b));
        let job = ExportWork::new(&media, &timeline, &marks, crop);
        let started = Instant::now();
        for note in &media.notes {
            eprintln!("sopen: export: {note}");
        }
        let (path, notes) = job
            .run(
                &mut file.origin,
                &media,
                &work_root,
                &mut |_| {},
                &cut::Stop::default(),
            )
            .map_err(|e| export_error(&e))?;
        let (in_s, out_s) = job.range();
        let line = format!(
            "exported {path} ({} → {}{}) in {:.1} s",
            clock_text(in_s),
            clock_text(out_s),
            job.crop()
                .map(|r| format!(", crop {},{} {}×{}", r.x, r.y, r.w & !1, r.h & !1))
                .unwrap_or_default(),
            started.elapsed().as_secs_f64()
        );
        // `SOPEN_AUTOEXPORT`: a scripted run without a window, never under the TUI.
        #[allow(clippy::print_stdout)]
        {
            println!("{}", super::with_notes(&line, &notes));
        }
        return Ok(Outcome {
            exported: true,
            ..Outcome::default()
        });
    }
    let title = file.origin.display();
    let size = match media.decode_size() {
        Some((w, h)) => [
            (w as f32 + 2.0 * super::chrome::CELL.x).clamp(640.0, 1280.0),
            (h as f32 + 150.0).clamp(420.0, 900.0),
        ],
        None => [1000.0, 460.0],
    };
    let mut window = MediaWindow::new(media, file, work_root, marks, sel, notices);
    window.timeline = timeline;
    window.unplanned = true;
    window.export_hold = hooks.export_hold;
    window.ask_close = state.ask_close;
    window.loading = state.loading;
    // A scripted run's edits are its state's, not the owner's: nothing of them is kept (07 §3).
    fresh.give(&mut window);
    window.save_as_hook = save_as_hook();
    let mut settle = window.settle_after();
    // Never exit with a write in flight without its outcome on the terminal, nor before
    // Discard's end of the journal is on disk — of any file the window showed.
    let outcome = match walk {
        Some(walk) => {
            let abs = window.home.1.clone();
            let walk = walk.with_media(fresh);
            let (walking, settles) =
                super::image::walk::Walking::new(Box::new(window), abs, walk, settle);
            let run = super::run_window(&title, size, walking, hooks);
            let outcome = super::image::walk::settle_all(&settles, true);
            run?;
            outcome
        }
        None => {
            let run = super::run_window(&title, size, window, hooks);
            let outcome = settle(true).unwrap_or_default();
            run?;
            outcome
        }
    };
    // The window found it cannot show the file: the open failed, as a file ffprobe cannot read
    // fails it.
    if let Some(why) = &outcome.failed {
        bail!("{why}");
    }
    Ok(outcome)
}

/// What a Save or an Export left behind when its sopen was killed: removed before this window
/// starts its own ([`crate::cache::sweep_stale_jobs`]).
fn sweep(cache: &Path) {
    for gone in crate::cache::sweep_stale_jobs(cache) {
        crate::debug!(
            "removed {} (left by a sopen that was killed)",
            gone.display()
        );
    }
}

/// `SOPEN_SAVE_AS=<folder>` (a receipt hook, read here as the hex window reads it): the media
/// window saves its edit as `<folder>/<stem>.edited<ext>` — without a window under
/// `SOPEN_AUTOSAVE`, else through the Save As modal once the state is on screen.
fn save_as_hook() -> Option<PathBuf> {
    std::env::var_os("SOPEN_SAVE_AS")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `SOPEN_SAVE_AS_HOLD_MS=<ms>`: the media window's Save As holds at its first progress at or
/// past 30 % for that long, so a screenshot shows it under way.
fn save_as_hold() -> Option<Duration> {
    std::env::var("SOPEN_SAVE_AS_HOLD_MS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .map(Duration::from_millis)
}

/// The words of the backup a Save landed with: PR #15's local copy, or the remote link (07
/// §5.3's "after" line on the first Save; later Saves name the link it keeps).
fn backup_words(backup: &Backup, host: &str) -> String {
    match backup {
        Backup::Local(path) => format!("original backed up at {}", path.display()),
        Backup::Linked(link) => file::link_after(host, link),
        Backup::Kept(link) => format!(
            "the original stays kept on {host} as {} (a hard link)",
            link.path
        ),
    }
}

/// `SOPEN_AUTOSAVE`: the state's edits saved without a window (exit 3 when refused). Its journal
/// goes when it ends — the edits are the state's — unless a request got no reply: then its
/// record is kept, and where is said, since it is what tells later whether that Save landed.
#[allow(clippy::print_stdout)] // A scripted run without a window: never under the TUI.
fn autosave(
    file: &mut MediaFile,
    media: &Media,
    timeline: &Timeline,
    marks: &Marks,
    work_root: &Path,
    hooks: &Hooks,
) -> Result<Outcome> {
    if timeline.is_identity() {
        bail!("SOPEN_AUTOSAVE on media needs an edit (SOPEN_STATE clips=, stereo=1 or op=r|l)");
    }
    if let Some(delay) = hooks.save_delay {
        eprintln!("waiting {} ms before saving", delay.as_millis());
        std::thread::sleep(delay);
    }
    file.start_pass(&media.input);
    let spec = edit_spec(media, timeline, (0, timeline.len()), None);
    let host = file.origin.host().to_string();
    let first_link = !file.origin.is_local();
    let said = AtomicBool::new(false);
    let report = |stage: Stage| {
        if first_link && matches!(stage, Stage::Rendering(_)) && !said.swap(true, SeqCst) {
            eprintln!("sopen: {}", file::link_ahead(&host));
        }
    };
    let slot = Mutex::new(None);
    let stop = AtomicBool::new(false);
    let job = file::Job {
        media,
        spec: &spec,
        only_turn: timeline.only_turn(),
        edits: edits_of(timeline, None, marks).text(),
        work_root,
        journal: &slot,
        stop: &stop,
        report: &report,
    };
    let saved = file.save(&job);
    match slot.into_inner().unwrap_or_else(|p| p.into_inner()) {
        Some(journal) if journal.pending_save().is_some() => {
            eprintln!(
                "sopen: the save's record is kept at {}",
                super::binary::tilde(journal.dir())
            );
        }
        Some(journal) => {
            if let Err(e) = journal.remove() {
                eprintln!("sopen: the kept edits could not be removed: {e:#}");
            }
        }
        None => {}
    }
    let mut outcome = Outcome::default();
    match saved? {
        Saved::Written {
            remote,
            backup,
            notes,
            not_kept,
            ..
        } => {
            outcome.saved = true;
            let mut line = format!(
                "saved {remote} ({}, {})",
                clock_text(spec.length()),
                file::save_words(media, timeline.only_turn())
            );
            if !matches!(backup, Backup::Local(_)) {
                line.push_str(&format!(" · {}", backup_words(&backup, &host)));
            }
            println!("{}", super::with_notes(&line, &not_kept));
            for note in notes {
                eprintln!("sopen: {note}");
            }
        }
        Saved::Refused { message } => {
            outcome.conflict = true;
            outcome.refused = Some(message);
        }
        Saved::Stopped { message } => bail!("{message}"),
        Saved::FoundLanded { line, .. } => bail!("{line}"),
        Saved::Ask(left) => bail!("not saved: an earlier save was cut off — {}", left.line),
        Saved::Unresolved { message } => bail!("{message}"),
    }
    Ok(outcome)
}

/// `SOPEN_AUTOSAVE` with `SOPEN_SAVE_AS=<folder>`: the state's edit rendered into
/// `<folder>/<stem>.edited<ext>` without a window (progress on stderr, `saved <path>` on
/// stdout; exit 0 saved, 3 not).
#[allow(clippy::print_stdout)] // A scripted run without a window: never under the TUI.
fn autosave_as(
    file: &MediaFile,
    media: Media,
    timeline: &Timeline,
    work_root: &Path,
    folder: &Path,
) -> Result<Outcome> {
    if timeline.is_identity() {
        bail!("SOPEN_SAVE_AS on media needs an edit (SOPEN_STATE clips=, stereo=1 or op=r|l)");
    }
    let spec = edit_spec(&media, timeline, (0, timeline.len()), None);
    let name = save_as_name(&media, &file.origin.parent().1);
    let size = save_as::Size::About(file::estimate_size(&media, &spec));
    let mut producer = file::MediaProducer {
        media: Arc::new(media),
        spec,
        work_root: work_root.to_path_buf(),
        hold: save_as_hold(),
        held: Arc::default(),
        #[cfg(test)]
        before_copy: None,
    };
    let (dest, _) = save_as::first_path(folder, &name);
    let decision = super::binary::Decision::new();
    let began = Instant::now();
    // A line per twentieth of the estimate (the hex window's pace), and the last one.
    let last = Mutex::new(None::<u64>);
    let step = (file::estimate_size(&producer.media, &producer.spec) / 20).max(1);
    let report = |done: u64| {
        let mut last = last.lock().unwrap_or_else(|p| p.into_inner());
        if last.is_some_and(|l| done < l.saturating_add(step)) {
            return;
        }
        *last = Some(done);
        eprintln!(
            "saving as {}: {}",
            dest.display(),
            save_as::progress_line(done, size, began.elapsed(), None)
        );
    };
    let ctl = save_as::Ctl::new(&decision, &report);
    let mut outcome = Outcome::default();
    match save_as::write(&dest, size, &mut producer, &ctl) {
        save_as::Outcome::Saved { path, notes, .. } => {
            println!("saved {}", path.display());
            for note in notes {
                eprintln!("sopen: {note}");
            }
            outcome.saved = true;
        }
        other => outcome.refused = Some(other.line()),
    }
    Ok(outcome)
}

/// The name Save As writes: the file's stem with the extension its render has (a render the
/// original's format cannot hold is written as Export writes it).
fn save_as_name(media: &Media, name: &str) -> String {
    let (stem, ext) = cut::stem_ext(name);
    match &media.plan {
        Some((_, out, _)) if !out.eq_ignore_ascii_case(ext) => format!("{stem}.{out}"),
        _ => name.to_string(),
    }
}

/// The window's edits as the journal keeps them (07 §3 `edits`): the clips in ticks, stereo, the
/// crop, In/Out.
fn edits_of(timeline: &Timeline, crop: Option<[u32; 4]>, marks: &Marks) -> Edits {
    Edits {
        rate: timeline.rate,
        source: timeline.source,
        clips: timeline.clips().iter().map(|c| (c.start, c.end)).collect(),
        stereo: timeline.stereo(),
        crop,
        marks: (
            marks.in_s.map(|t| timeline.tick(t)),
            marks.out_s.map(|t| timeline.tick(t)),
        ),
        turn: timeline.turn(),
    }
}

/// The media window inside another window (the file browser): the window [`open`] shows for
/// the probed `media`, without the receipt hooks. `cache` is where exports are staged and Save
/// keeps its backup.
pub fn embed(origin: Origin, media: Media, cache: &Path, notices: Vec<String>) -> super::Embedded {
    hosted(hosted_window(origin, media, cache, notices))
}

/// The window [`embed`] hosts, not handed over yet.
fn hosted_window(origin: Origin, media: Media, cache: &Path, notices: Vec<String>) -> MediaWindow {
    sweep(cache);
    let work_root = crate::cache::exports_root(cache);
    MediaWindow::new(
        media,
        MediaFile::new(origin, cache),
        work_root,
        Marks::default(),
        Selection::default(),
        notices,
    )
}

/// `window` as the file browser hosts it: its outcome settled once its writes are done.
fn hosted(window: MediaWindow) -> super::Embedded {
    let settle = window.settle_after();
    super::Embedded {
        window: Box::new(window),
        settle,
    }
}

/// [`embed`] for a remote file read through `source` (06 §7.4, [`Media::stream`]): the probe
/// runs here, on the caller's thread (a route's worker), and the window works out how Save and
/// Export render the file itself.
pub fn embed_stream(
    origin: Origin,
    source: Source,
    cache: &Path,
    notices: Vec<String>,
) -> Result<super::Embedded> {
    let (_, name) = origin.parent();
    let media = Media::stream(source, &name, &origin.display())?;
    Ok(embed_streamed(origin, media, cache, notices))
}

/// [`embed_stream`]'s window for `media` a route's worker probed already ([`Media::stream`]):
/// nothing slow runs here, so the window is made on the frame that shows it. The window works out
/// how Save and Export render the file itself.
pub fn embed_streamed(
    origin: Origin,
    media: Media,
    cache: &Path,
    notices: Vec<String>,
) -> super::Embedded {
    let mut window = hosted_window(origin, media, cache, notices);
    window.unplanned = true;
    hosted(window)
}

/// The `play` input [`Media::stream`] probes (06 §7.4): `source` served by a byte server of its
/// own, an mp3 with a LAME `Info` tag seeking fast — for a run that probes it under a watch of
/// its own (the file browser's preview, [`preview::prepare`]; the `.ts` refine). `cancel`
/// (its caller's stop) ends an mp3's tag read as [`crate::remote::Cancelled`].
pub fn served_input(source: Source, name: &str, shown: &str, cancel: &AtomicBool) -> Result<Input> {
    let fastseek = seeks_fast(&source, name, cancel)?;
    Ok(ffmpeg::Served::start(source, name, shown, fastseek)?.input(Kind::Play))
}

/// The media window as a preview in the file browser (02 §4.2): told it is one before its first
/// pass, showing what the preview's preparation made ([`preview::prepare`]). Its hand-over is
/// [`super::Window::set_preview`] `false`.
pub fn embed_preview(origin: Origin, made: preview::Prepared, cache: &Path) -> super::Embedded {
    hosted(MediaWindow::previewing(origin, made, cache))
}

/// Prints a finished export to the terminal — on the standard error, which `sopen --tui` keeps
/// until it lets the terminal go (the standard output is its screen) — records it and returns
/// the one-line status and what must be shown whole (the disclosure rows): what the export did
/// not keep, or the error.
fn report_export(
    result: Result<(String, Vec<String>)>,
    outcome: &mut Outcome,
) -> (Status, Vec<String>) {
    match result {
        Ok((path, notes)) => {
            outcome.exported = true;
            eprintln!("{}", super::with_notes(&format!("exported {path}"), &notes));
            (Status::info(format!("exported {path}")), notes)
        }
        Err(e) if crate::remote::is_cancelled(&e) => {
            eprintln!("sopen: {EXPORT_CANCELLED}");
            (Status::info(EXPORT_CANCELLED), Vec::new())
        }
        Err(e) => {
            let e = export_error(&e);
            eprintln!("sopen: {e:#}");
            (Status::error("export failed"), vec![format!("{e:#}")])
        }
    }
}

/// Prints a finished save (on the standard error, as [`report_export`]), records it and returns
/// the status and the rows to show whole. `host` is how the file's host is named in the backup
/// link's words.
fn report_save(result: &Result<Saved>, outcome: &mut Outcome, host: &str) -> (Status, Vec<String>) {
    match result {
        Ok(Saved::Written {
            remote,
            backup,
            notes,
            not_kept,
            media,
        }) => {
            outcome.saved = true;
            outcome.refused = None;
            let words = backup_words(backup, host);
            let line = match backup {
                Backup::Local(_) => format!("saved {remote}"),
                _ => format!("saved {remote} · {words}"),
            };
            eprintln!("{}", super::with_notes(&line, not_kept));
            for note in notes {
                eprintln!("sopen: {note}");
            }
            let mut shown: Vec<String> = Vec::new();
            // The link's words are read whole (07 §5.3: "the owner is told, after").
            if matches!(backup, Backup::Linked(_)) {
                shown.push(words.clone());
            }
            shown.extend(notes.iter().chain(not_kept).cloned());
            if let Err(e) = media.as_ref() {
                shown.push(format!(
                    "saved, but sopen cannot read the result back ({e}); editing is off — close \
                     and open the file again"
                ));
            }
            (Status::info(format!("saved {remote} · {words}")), shown)
        }
        Ok(Saved::Refused { message, .. }) => {
            outcome.conflict = true;
            outcome.refused = Some(message.clone());
            eprintln!("sopen: {message}");
            (
                Status::error("not saved: the file changed"),
                vec![message.clone()],
            )
        }
        Ok(Saved::Stopped { message }) => {
            eprintln!("sopen: {message}");
            (Status::info(message.clone()), Vec::new())
        }
        Ok(Saved::FoundLanded { line, media }) => {
            outcome.saved = true;
            outcome.refused = None;
            eprintln!("sopen: {line}");
            let mut shown = vec![line.clone()];
            if !matches!(media.as_deref(), Some(Ok(_))) {
                shown.push(
                    "editing is off: the file now holds that save — close and open it again"
                        .to_string(),
                );
            }
            (Status::info(line.clone()), shown)
        }
        Ok(Saved::Ask(left)) => (
            Status::error("not saved: answer the question about the interrupted save's file"),
            vec![left.line.clone()],
        ),
        Ok(Saved::Unresolved { message }) => {
            outcome.refused = Some(message.clone());
            eprintln!("sopen: {message}");
            (Status::error("save outcome unknown"), vec![message.clone()])
        }
        Err(e) => {
            eprintln!("sopen: {e:#}");
            let status = if crate::remote::is_outcome_unknown(e) {
                "save outcome unknown"
            } else {
                "save failed"
            };
            (Status::error(status), vec![format!("{e:#}")])
        }
    }
}

struct ExportJob {
    /// 0..=1000 (per mille), written by the worker.
    progress: Arc<AtomicU32>,
    rx: Receiver<Result<(String, Vec<String>)>>,
    /// Its Cancel (the progress row's button, and Esc while it runs).
    stop: Arc<cut::Stop>,
}

struct SaveJob {
    progress: Arc<AtomicU32>,
    rx: Receiver<Result<Saved>>,
    close_after: bool,
    /// Esc: the Save stops before its rename ([`file::Stop`]).
    stop: Arc<AtomicBool>,
    /// What it does now, for the status row.
    stage: Arc<Mutex<Option<Stage>>>,
    /// How the file's host is named in what is said.
    host: String,
    /// The edits' revision when it started: the Save's worker keeps that one first (none is
    /// taken while it runs).
    rev: u64,
}

/// A write still running when the window went: its opener waits for it and prints it.
enum Leftover {
    Export(ExportJob),
    Save(SaveJob),
}

impl Leftover {
    /// Takes what it reported — waiting for it (`wait`), or only once it has finished — and
    /// prints and counts it; false while it still runs (without `wait`).
    fn settle(&self, wait: bool, outcome: &mut Outcome) -> bool {
        let what = match self {
            Leftover::Export(_) => "an export",
            Leftover::Save(_) => "a save",
        };
        if wait {
            eprintln!("sopen: the window closed during {what}; waiting for it to finish");
        }
        fn take<T>(rx: &Receiver<Result<T>>, wait: bool, what: &str) -> Option<Result<T>> {
            let stopped = || Err(anyhow::anyhow!("{what} stopped without a result"));
            if wait {
                return Some(rx.recv().unwrap_or_else(|_| stopped()));
            }
            match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(stopped()),
            }
        }
        match self {
            Leftover::Export(job) => match take(&job.rx, wait, "the export") {
                Some(result) => {
                    let _ = report_export(result, outcome);
                    true
                }
                None => false,
            },
            Leftover::Save(job) => match take(&job.rx, wait, "the save") {
                Some(result) => {
                    let _ = report_save(&result, outcome, &job.host);
                    true
                }
                None => false,
            },
        }
    }
}

/// The transport row's words for a running Save: where it is (07 §4.5's `checking the file for
/// Save — 37 %`, the render's percent, the link, the upload).
fn save_stage_text(stage: Option<Stage>, per_mille: u32) -> String {
    let percent = |f: f64| (f * 100.0).clamp(0.0, 100.0).floor();
    match stage {
        None | Some(Stage::Keeping) => "saving — keeping the edits…".to_string(),
        Some(Stage::Checking(f)) => format!("checking the file for Save — {:.0} %", percent(f)),
        Some(Stage::Rendering(_)) => format!("saving {:.0} %", per_mille as f32 / 10.0),
        Some(Stage::Linking) => "saving — keeping the original…".to_string(),
        Some(Stage::Uploading) => "saving — uploading…".to_string(),
    }
}

/// A clipboard shortcut whose key has not come up yet (see the image window's `Held`):
/// egui-winit repeats the event while the key is held; only the first one acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Cut,
    Paste,
}

/// An edit tried while a Save runs (07 §10).
const SAVING: &str = "saving — editing resumes when the save is done";
/// An edit tried while editing is off for another reason (a Save's outcome unknown, a Save that
/// could not be read back, a question up).
const EDITING_OFF: &str = "editing is off now: a turn is an edit";

/// Restore refused (07 §3) while a write to the window's own journal is on its way, or while it
/// keeps the record of a Save whose outcome is unknown.
const BEING_KEPT: &str = "this window's edits are being kept: Restore once that is done";
const KEEPS_A_SAVE: &str =
    "this window's journal keeps the record of a save whose outcome is unknown: not restored";

/// The stream's connection ([`Source::session`]) each decode of the window last began on; the
/// paused frame's, once it failed, is that of the decode that did ([`Reply::began`]).
#[derive(Default)]
struct BeganOn {
    frame: Option<u64>,
    wave: Option<u64>,
    play: Option<u64>,
}

struct MediaWindow {
    media: Arc<Media>,
    file: Arc<Mutex<MediaFile>>,
    title: String,
    can_replace: bool,
    work_root: PathBuf,
    timeline: Timeline,
    /// Source ranges of this file (the system clipboard is not used for media).
    clipboard: Vec<Clip>,
    marks: Marks,
    sel: Selection,
    tex: Option<TextureHandle>,
    /// Whose textures `tex` is among (`image::textures_of`), and the frame's pixels, to make it
    /// again in another context's (a switch, 10 §7.2).
    tex_in: usize,
    frame: Option<Arc<egui::ColorImage>>,
    /// The frame on screen (timeline time, source frame when known) and the one asked for.
    tex_at: Option<(f64, Option<Tick>)>,
    /// Tests: the pixels of the frame on screen, as they were put up.
    #[cfg(test)]
    shown_rgba: Vec<u8>,
    /// The browser keeps the host's link (19 §3): what a loss of it cut off is done again once the
    /// stream is back ([`MediaWindow::go_on`]).
    linked: bool,
    began_on: BeganOn,
    /// What the status row says of a frame or a playback the loss of the host cut off: gone with
    /// the frame, or once the playback goes on.
    lost: Option<String>,
    /// Where it stopped the playback, which goes on from there: owed while the playhead stays,
    /// whether or not the frame there came.
    replay: Option<f64>,
    /// Why the paused frame asked for last could not be had. A picture is shown only with the
    /// place it is of: while this is set none is, and this is said where it would be.
    frame_failed: Option<String>,
    want: Option<(f64, Tick)>,
    scrub: Option<Scrubber>,
    wave: Option<wave::Decode>,
    /// The waveform's columns for (timeline revision, columns, lanes).
    columns: Columns,
    player: Option<Player>,
    job: Option<ExportJob>,
    save: Option<SaveJob>,
    status: Status,
    outcome: Arc<Mutex<Outcome>>,
    started: bool,
    painted: bool,
    /// Close was asked for during an export: close when it is done.
    close_when_done: bool,
    /// Close was asked for during a save: close when it is done (and nothing is unsaved).
    close_when_saved: bool,
    close_ok: bool,
    /// The unsaved-changes prompt is up.
    prompt: bool,
    /// Saves that wrote the file (a Save, or a cut-off one found landed):
    /// [`super::Window::saves_landed`].
    saves_landed: u64,
    /// Hidden as a view of the file browser's viewer (08 §5): its playback stopped where it
    /// was; the frame there is sought again when it is shown.
    reseek: bool,
    /// Hidden as a view, its waveform's decode was stopped ([`MediaWindow::peaks`] holds what
    /// it had read): it goes on when the window is shown.
    rewave: bool,
    /// `SOPEN_STATE` `close=ask`: closing is asked for on the first pass.
    ask_close: bool,
    /// A Save landed but its file could not be read back: no more edits.
    stale: bool,
    /// Where a write still in flight goes if the window is dropped; `open` waits for it.
    leftover: Arc<Mutex<Option<Leftover>>>,
    /// The end of the journal (Discard, or nothing left to keep) when the window went while a
    /// generation was on its way ([`MediaWindow::settle_journal`]); `open` waits for it too.
    journal_end: super::JournalEnd,
    /// Receipt hook: start an Export on open and hold it at 30 % (AGENTS.md "Receipts").
    export_hold: Option<std::time::Duration>,
    /// Playback paused by a timeline drag, to resume on release.
    resume: bool,
    /// Where a drag on the timeline started (timeline seconds): it selects from there.
    drag: Option<f64>,
    held: Option<Held>,
    /// A V key-down arrived (a plain V), and a paste was handled, since the last V key-up: a
    /// key-up with neither is Cmd/Ctrl+V whose press egui-winit swallowed (an empty system
    /// clipboard sends no event).
    v_down: bool,
    pasted: bool,
    /// Where playback sound goes: the device (tests: the null sink).
    sink: Sink,
    /// Where the last pass drew the frame (screen ↔ source pixels) and the timeline.
    map: Option<Map>,
    timeline_rect: Option<Rect>,
    /// Lines from open that must be read whole and stay (see [`super::disclosures`]).
    opened: Vec<String>,
    /// What the last write reported that must be read whole, and the next such report, held
    /// while the button is down.
    notices: Vec<String>,
    pending_notices: Option<Vec<String>>,
    /// A preview in the file browser (02 §4.2): the frame or the waveform its preparation made
    /// ([`preview`]) in a single-lined frame, with its size and duration, no bars, no input —
    /// and nothing running: no decoder, no playback, no hash of the file. The hand-over
    /// ([`super::Window::set_preview`] `false`) starts the window from what the preview has.
    preview: bool,
    /// The preview's frame, the source's frame 0: the paused-frame decoder starts with it kept.
    first: Option<Arc<Vec<u8>>>,
    /// The preview's peaks, and how many seconds of the sound they cover (`None`: all of it):
    /// the waveform's decode goes on from there.
    peaks: Option<(wave::Source, Option<f64>)>,
    /// sopen's cache: swept of dead jobs when the window starts (a preview's at its hand-over).
    cache_root: Option<PathBuf>,
    /// How Save and Export render the file is not worked out yet (`media.plan`): the window
    /// does it when it starts ([`MediaWindow::start_planning`]).
    unplanned: bool,
    /// What ffmpeg's H.264 encoder takes, being asked on a thread of its own (a video above 8
    /// bits): until it answers, Save and Export are not available and the status says so.
    planning: Option<Planning>,
    /// The time the encoder question is held to (tests move it).
    clock: preview::Clock,
    /// The receipt hook's Export ([`MediaWindow::export_hold`]) was started.
    hold_started: bool,
    /// The file cannot be shown after all (no frame of it decodes): why. The window has asked
    /// to be closed ([`super::Window::failure`]).
    failed: Option<String>,
    /// A streamed file's stats line (06 §11): `first` was marked, and an `input` waits for its
    /// `ready` — since when, and what the stream had fetched then (the read's progress is
    /// shown while it takes long: a far seek in a long VBR mp3 reads the file up to it, 06
    /// §7.4).
    marked: bool,
    asked: Option<(Instant, u64)>,
    /// `SOPEN_STATE` `loading=1` (06 §11): a sound is ready to be shot at its first peaks from
    /// the stream, the rest of the waveform still being read, instead of once it is whole.
    loading: bool,
    /// Tests: how often playback was started (the audio output is opened there).
    #[cfg(test)]
    plays: usize,
    /// Why Save is off for this file (no one-step replace, no hard links on its server).
    save_off: Option<String>,
    /// A file at a revision ([`super::Window::set_read_only`]): it plays and selects, but
    /// nothing is edited, saved or exported, no journal is written and none of an earlier
    /// session's is looked for (that look may reconcile a cut-off Save on the file).
    at_revision: bool,
    /// The file's host as named in what is said, and whether it is this machine.
    host: String,
    local: bool,
    /// The session's journal (07 §3): made at the first generation, shared with a Save's
    /// worker, which keeps the edits in it before anything else.
    journal: Arc<Mutex<Option<Journal>>>,
    /// Bumped when a Save starts: a generation begun before that finds it moved when it takes
    /// the journal, and writes nothing — it can never bring a retired journal back.
    journal_epoch: Arc<AtomicU64>,
    /// The journal's folder once a generation of it is kept (`kept at <journal>`).
    journal_dir: Option<PathBuf>,
    schedule: Schedule,
    /// The edits' text as last seen (with whether the file's evidence was known then), and a
    /// revision counted here for every change of it.
    journal_text: (String, bool),
    journal_rev: u64,
    /// A generation being written in the background: the revision it holds.
    writing: Option<Receiver<Written>>,
    /// Discard was chosen: the journal goes with the window, unwritten.
    discard: bool,
    /// A scripted run (`SOPEN_SCREENSHOT`, `SOPEN_AUTOSAVE`): its edits are its state's.
    scripted: bool,
    /// The window had the keyboard focus on the last pass (losing it writes the edits at once).
    focused: bool,
    /// A generation is to be written at once (focus loss, closing), on a worker, as soon as
    /// none is on its way.
    write_soon: bool,
    /// Tests: while set, the journal's tick writes no generation — the schedule still takes
    /// every change — so a state a test builds over several passes is not cut by 250 ms of wall
    /// clock.
    #[cfg(test)]
    tick_held: bool,
    /// Tests: a background generation waits here before it takes the journal (a keep on its
    /// way, held on a slow disk, whatever the journal holds).
    #[cfg(test)]
    generation_gate: Option<Arc<AtomicBool>>,
    /// Closing waits for that generation; it is asked again once it is written.
    close_after_kept: bool,
    /// What a generation holds besides the edits, the window's own copy (never the file's,
    /// which a worker may hold): the baseline, where the journals are, the disk they are on.
    baseline: crate::remote::Fingerprint,
    home: (String, String, PathBuf),
    journal_fs: Arc<dyn journal::Fs>,
    /// The baseline pass of the file as opened, once started (07 §4.5).
    pass: Option<Arc<file::Pass>>,
    /// What an earlier session left (07 §3): the rows, the listing on its way.
    rows: Vec<Row>,
    recovering: Option<Receiver<Vec<Row>>>,
    recovery_started: bool,
    /// A Restore being taken over on a worker: the journal and its edits.
    #[allow(clippy::type_complexity)]
    restoring: Option<Receiver<std::result::Result<(Journal, Edits), String>>>,
    /// A row's question or a live one, answered on a worker: the row's index (`None`: the live
    /// question), the orphan it was asked for, and the answer's line.
    answering: Option<Receiver<Answered>>,
    /// A Save of this session cut off left a file its record cannot prove its own: the
    /// question, in its own row. Save waits for the answer.
    left: Option<LeftTemp>,
    /// The last Save's upload got no reply: editing waits until the next Save tells how it
    /// went (07 §3.1), so the edits stay those it wrote.
    unknown: bool,
    /// The Save As modal (07 §7), whether the window closes once it lands, and the edits it is
    /// writing.
    save_as: Option<(SaveAs, bool, String)>,
    /// The edits a Save As put in a new file: nothing to ask about on close while they are
    /// the window's.
    copied: Option<String>,
    /// `SOPEN_SAVE_AS` in a window: the folder the modal saves to once the state is on screen.
    save_as_hook: Option<PathBuf>,
    save_as_folder: Option<PathBuf>,
    /// The hook's Save As holds (`SOPEN_SAVE_AS_HOLD_MS`): the screenshot is taken then.
    save_as_held: Arc<AtomicBool>,
    /// Tests: the Save As modal's chooser.
    #[cfg(test)]
    chooser: Option<Box<dyn Fn() -> Box<dyn super::binary::Chooser>>>,
    /// The picture's view (08 §4a): contain or fill, zoom, pan — in its shape's units, its
    /// rectangle in source pixels ([`zoom`]).
    view: zoom::View,
    /// Full screen (`F`, 08 §4a): the frame over the whole screen, one status row, the
    /// transport while the pointer moves.
    full: bool,
    /// The span (`Shift+F`, 17 §4): a video's full screen over every display — never without
    /// `full`.
    span: bool,
    /// Playback starts again at the end (`Shift+L`, 08 §4a): on by default for a video.
    looping: bool,
    /// The running playback loops the selection (17 §5's A-B loop): decided where the owner
    /// starts it or moves the playhead ([`MediaWindow::start_play`], [`MediaWindow::moved`]) —
    /// inside the selection, with the loop on — and kept by every restart after (a speed, a
    /// decode size, a turn, the loop's own), so a whole playback stays whole.
    looped: bool,
    /// Where the playback running now started (timeline seconds): only one that went on from
    /// there loops, so a file that ends at once is not started again and again.
    played_from: f64,
    /// The room the frame was last drawn in (points): what a key's zoom is about.
    room: Option<Vec2>,
    /// When the pointer last moved over the window: full screen's transport is shown until
    /// [`TRANSPORT_SHOWN`] after it, and while the pointer is on it.
    pointer_moved: Option<Instant>,
    transport_rect: Option<Rect>,
    /// The size frames are decoded at now (08 §4a: as shown, full screen or zoomed; else at most
    /// 1280 wide), and the size the view asks for, since when ([`DECODE_REST`]).
    decode: Option<(u32, u32)>,
    decode_wish: Option<((u32, u32), Instant)>,
    /// A file at a revision's turn, on screen only (VW-orient, owner message 36: a turn is
    /// always possible in a viewer; nothing of a read-only file is saved or kept).
    shown_turn: u8,
    /// This window's number, new again when it reads its file again ([`made`]): where the keys
    /// of the frames it hands a terminal start, so no other window's frame — another file, or
    /// this one before a Save — is ever taken for one of its own (X7-video).
    made: u64,
    /// The key of the frame on screen as a terminal draws it ([`MediaWindow::key_of_frame`]), and
    /// that frame as a picture, made once a frame ([`MediaWindow::terminal_frame`]).
    frame_key: u64,
    term_frame: Option<super::cells::Picture>,
    /// In a terminal (X7-video): the region's pixels — its cells × the cell's — as the last
    /// pass laid it out (none: it has no inside), and the decode size the terminal chose last; a
    /// decode not of its choosing (the window's, before the switch back) is replaced at once.
    region_px: Option<(u32, u32)>,
    terminal_decode: Option<(u32, u32)>,
    /// How many times as fast playback goes (17 §5: `[ ] { } \`, 0.25×–4×) — this window's,
    /// never an edit: Save and Export write what they write at 1×.
    speed: f64,
    /// The audio stream playback plays (17 §5, PL-tracks: `#` the next one), its index among the
    /// audio streams (`-map 0:a:N`): the file's first pick when the window is made, none without
    /// audio — this window's, never an edit: Save and Export map every stream themselves.
    track: Option<usize>,
    /// The sound muted (Shift+M) — this window's; the volume is the run's.
    muted: bool,
    /// Where the volume is kept, in percent: the process's [`VOLUME`] (tests give a window one
    /// of its own, so tests running at once do not move each other's).
    volume: &'static AtomicU32,
    /// The state folder its place is kept in ([`resume`], 17 §5): its opener's, else what its
    /// context offers at its first look ([`resume::offered`]); none, nowhere.
    resume_dir: Option<PathBuf>,
    /// Its place is only read, never written: a scripted run's file browser offered the folder so.
    resume_read_only: bool,
    /// Where the window put the playhead once it had looked for its place
    /// ([`MediaWindow::resume_once`]): until then, and while the playhead is still there,
    /// closing keeps nothing (a window closed before it looked, or never moved, forgets
    /// nothing either).
    opened_at: Option<f64>,
    /// `<` or `>` (17 §5): the folder's previous or next video or sound asked for, taken once
    /// by its host ([`super::Window::take_step`]).
    step: Option<i8>,
}

/// A generation written in the background: the revision it holds, and the journal it kept them in
/// (`None` when it found the journal moved on: a Save started) or why it could not.
type Written = (u64, std::result::Result<Option<PathBuf>, String>);

/// Who an answer on a worker is for.
enum Asker {
    /// The live window's question about a temp ([`Saved::Ask`]).
    Live,
    /// The recovery row at this index; the row comes back with the answer.
    Row(usize),
    /// A row's Discard.
    Discard,
}

/// An answer on a worker: who asked, the row back (a row's), and the line or why it failed.
type Answered = (Asker, Option<Row>, std::result::Result<String, String>);

impl MediaWindow {
    /// The window as `open` makes it. `notices` (where earlier copies' unsaved edits went) are
    /// read whole, in the always-visible rows, for the whole session.
    fn new(
        media: Media,
        file: MediaFile,
        work_root: PathBuf,
        marks: Marks,
        sel: Selection,
        notices: Vec<String>,
    ) -> Self {
        let mut file = file;
        file.hash_in_background();
        Self::unstarted(media, file, work_root, marks, sel, notices)
    }

    /// [`MediaWindow::new`] before anything of it runs: the file as opened is not hashed yet.
    fn unstarted(
        media: Media,
        file: MediaFile,
        work_root: PathBuf,
        marks: Marks,
        sel: Selection,
        notices: Vec<String>,
    ) -> Self {
        let timeline = Timeline::new(media.rate(), media.ticks());
        let can_replace = file.origin.can_replace();
        let save_off = file.save_off();
        let pass = file.pass();
        let (baseline, home, journal_fs) = (
            file.origin.at.fingerprint(),
            file.place(),
            file.journal_fs.clone(),
        );
        let (looping, decode) = (media.video.is_some(), media.decode_size());
        let track = media.probe.first_pick();
        Self {
            view: zoom::View::default(),
            full: false,
            span: false,
            looping,
            looped: false,
            played_from: 0.0,
            room: None,
            pointer_moved: None,
            transport_rect: None,
            decode,
            decode_wish: None,
            shown_turn: 0,
            made: made(),
            frame_key: 0,
            term_frame: None,
            region_px: None,
            terminal_decode: None,
            speed: 1.0,
            track,
            muted: false,
            volume: &VOLUME,
            resume_dir: None,
            resume_read_only: false,
            opened_at: None,
            step: None,
            save_off,
            at_revision: false,
            write_soon: false,
            #[cfg(test)]
            tick_held: false,
            #[cfg(test)]
            generation_gate: None,
            close_after_kept: false,
            baseline,
            home,
            journal_fs,
            host: file.origin.host().to_string(),
            local: file.origin.is_local(),
            journal: Arc::default(),
            journal_epoch: Arc::default(),
            journal_dir: None,
            schedule: Schedule::default(),
            journal_text: (String::new(), false),
            journal_rev: 0,
            writing: None,
            discard: false,
            scripted: false,
            focused: true,
            pass,
            rows: Vec::new(),
            recovering: None,
            recovery_started: false,
            restoring: None,
            answering: None,
            left: None,
            unknown: false,
            save_as: None,
            copied: None,
            save_as_hook: None,
            save_as_folder: None,
            save_as_held: Arc::default(),
            #[cfg(test)]
            chooser: None,
            title: file.origin.display(),
            can_replace,
            media: Arc::new(media),
            file: Arc::new(Mutex::new(file)),
            work_root,
            timeline,
            clipboard: Vec::new(),
            marks,
            sel,
            tex: None,
            tex_in: 0,
            frame: None,
            tex_at: None,
            #[cfg(test)]
            shown_rgba: Vec::new(),
            linked: false,
            began_on: BeganOn::default(),
            lost: None,
            replay: None,
            frame_failed: None,
            want: None,
            scrub: None,
            wave: None,
            columns: None,
            player: None,
            job: None,
            save: None,
            status: Status::default(),
            outcome: Arc::default(),
            started: false,
            painted: false,
            close_when_done: false,
            close_when_saved: false,
            close_ok: false,
            prompt: false,
            saves_landed: 0,
            reseek: false,
            rewave: false,
            ask_close: false,
            stale: false,
            leftover: Arc::default(),
            journal_end: super::JournalEnd::default(),
            export_hold: None,
            resume: false,
            drag: None,
            held: None,
            v_down: false,
            pasted: false,
            sink: Sink::Device,
            map: None,
            timeline_rect: None,
            opened: notices,
            notices: Vec::new(),
            pending_notices: None,
            preview: false,
            first: None,
            peaks: None,
            cache_root: None,
            unplanned: false,
            planning: None,
            clock: Arc::new(Instant::now),
            hold_started: false,
            failed: None,
            marked: false,
            asked: None,
            loading: false,
            #[cfg(test)]
            plays: 0,
        }
    }

    /// The window as a preview ([`embed_preview`]): what `made` holds is all it shows.
    fn previewing(origin: Origin, made: preview::Prepared, cache: &Path) -> Self {
        let preview::Prepared {
            media,
            frame,
            wave,
            cut,
            planned,
        } = made;
        let mut window = Self::unstarted(
            media,
            MediaFile::new(origin, cache),
            crate::cache::exports_root(cache),
            Marks::default(),
            Selection::default(),
            Vec::new(),
        );
        window.preview = true;
        window.unplanned = !planned;
        window.first = frame;
        window.peaks = wave.map(|peaks| (peaks, cut));
        window.cache_root = Some(cache.to_path_buf());
        window
    }

    fn audio_only(&self) -> bool {
        self.media.video.is_none()
    }

    fn crop(&self) -> Option<[u32; 4]> {
        self.media.source_size().and_then(|b| self.sel.pixels(b))
    }

    /// The timeline's length in seconds.
    fn length(&self) -> f64 {
        self.timeline.secs(self.timeline.len())
    }

    /// The time of the frame on screen (timeline seconds).
    #[cfg(test)]
    fn tex_pts(&self) -> Option<f64> {
        self.tex_at.map(|(t, _)| t)
    }

    /// The frame asked for (at the playhead, of the timeline as it is now) is on screen.
    fn frame_ready(&self) -> bool {
        self.want
            .is_some_and(|(t, key)| self.tex_at == Some((t, Some(key))))
    }

    /// As it was opened, and idle: nothing edited — no edit to undo or redo either — and no
    /// Save or Export running. Only such a window may close by itself.
    fn as_opened(&self) -> bool {
        let tl = &self.timeline;
        tl.is_identity() && !tl.can_undo() && !tl.can_redo() && !self.busy() && !self.sel.is_set()
    }

    /// Edits a Save writes: the output is not the file as it is. (The crop is not one: Save
    /// writes the edit list only, never the rectangle — Export crops, 01 A4.)
    fn unsaved(&self) -> bool {
        !self.timeline.is_identity()
    }

    /// Edits closing would lose: [`Self::unsaved`]'s, or a crop drawn — one the journal keeps
    /// (07 §2) and Restore draws again.
    fn has_edits(&self) -> bool {
        self.unsaved() || self.crop().is_some()
    }

    /// Edits that are nowhere else either: not in a file a Save As wrote (07 §7, "What it
    /// counts as"). Closing asks only about these, and the journal keeps them.
    fn unsaved_nowhere(&self) -> bool {
        self.has_edits() && self.copied.as_deref() != Some(self.edits().text().as_str())
    }

    /// The window's edits as the journal keeps them.
    fn edits(&self) -> Edits {
        edits_of(&self.timeline, self.crop(), &self.marks)
    }

    /// Why Save cannot write the edit back here ([`file::save_block`]): a turn alone a copy
    /// writes is not held to the render's limits (VW-orient).
    fn save_block(&self) -> Option<String> {
        file::save_block(&self.media, self.timeline.only_turn())
    }

    fn busy(&self) -> bool {
        self.job.is_some()
            || self.save.is_some()
            || self.save_as.as_ref().is_some_and(|m| m.0.busy())
    }

    /// Editing is possible: no save running (it renders the list as it was) or whose outcome
    /// is unknown, nothing stale, no dialog up.
    fn editable(&self) -> bool {
        self.save.is_none()
            && !self.at_revision
            && !self.stale
            && !self.prompt
            && !self.unknown
            && self.save_as.is_none()
            && self.restoring.is_none()
    }

    /// The frame on screen as one of `ctx`'s textures: made there again from its pixels when the
    /// texture kept is another context's (a switch, 10 §7.2).
    fn rehome(&mut self, ctx: &egui::Context) {
        let here = super::image::textures_of(ctx);
        if let (Some(_), Some(frame)) = (&self.tex, &self.frame) {
            if self.tex_in != here {
                let tex = ctx.load_texture("frame", frame.clone(), egui::TextureOptions::LINEAR);
                (self.tex, self.tex_in) = (Some(tex), here);
            }
        }
    }

    fn show_frame(&mut self, ctx: &egui::Context, rgba: &[u8], t: f64, key: Option<Tick>) {
        let Some((w, h)) = self.decode else {
            return;
        };
        // A frame decoded at the size before the decoders were started again (08 §4a): the
        // one on screen stays until one of this size comes.
        if rgba.len() != (w * h * 4) as usize {
            return;
        }
        let image = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            [w as usize, h as usize],
            rgba,
        ));
        let here = super::image::textures_of(ctx);
        match &mut self.tex {
            Some(tex) if self.tex_in == here => {
                tex.set(image.clone(), egui::TextureOptions::LINEAR)
            }
            _ => {
                let tex = ctx.load_texture("frame", image.clone(), egui::TextureOptions::LINEAR);
                (self.tex, self.tex_in) = (Some(tex), here);
            }
        }
        self.frame = Some(image);
        self.tex_at = Some((t, key));
        self.frame_key = self.key_of_frame(t, key);
        self.term_frame = None;
        self.frame_failed = None;
        // The frame where the playback stopped is not what the loss cut off: that is still owed.
        if self.replay != Some(self.marks.t) {
            self.unsay_lost();
        }
        #[cfg(test)]
        {
            self.shown_rgba = rgba.to_vec();
        }
        // A frame of the playback, or the paused frame asked for.
        if key.is_none() || self.frame_ready() {
            self.shown();
        }
    }

    /// The key a terminal draws the frame of timeline time `t` (source frame `key`, when known)
    /// under (X7-video): this window's number, the timeline's revision, the decode size and the
    /// turn — what else gives other pixels at the same time — and the frame's time and source
    /// frame. The same frame shown again is not sent again; any other one is.
    fn key_of_frame(&self, t: f64, key: Option<Tick>) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        let of = (
            self.made,
            self.timeline.rev(),
            self.decode,
            self.media.turn(),
        );
        (of, t.to_bits(), key).hash(&mut hasher);
        hasher.finish()
    }

    /// The frame on screen as a terminal draws it (X7-video): its pixels, under its key
    /// ([`MediaWindow::key_of_frame`]) — made once a frame, from the frame whichever backend put it
    /// up (a frame of the window's playback, after the switch back, too).
    fn terminal_frame(&mut self) -> Option<super::cells::Picture> {
        let frame = self.frame.as_ref()?;
        if let Some(made) = self.term_frame.as_ref().filter(|p| p.key == self.frame_key) {
            return Some(made.clone());
        }
        let [w, h] = frame.size;
        let rgba: Vec<u8> = (frame.pixels.iter())
            .flat_map(|p| p.to_srgba_unmultiplied())
            .collect();
        let pixels = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
        let picture = super::cells::Picture {
            key: self.frame_key,
            pixels: Arc::new(pixels),
        };
        self.term_frame = Some(picture.clone());
        Some(picture)
    }

    /// The file's stream, whose stats line has the window's events (06 §11); `None` for a
    /// local file.
    fn stream(&self) -> Option<Source> {
        self.media.input.served().map(|s| s.source().clone())
    }

    /// The stream's connection now ([`BeganOn`]).
    fn session(&self) -> Option<u64> {
        self.stream().and_then(|s| s.session())
    }

    /// Whether what began on the stream's connection `began` ended with it: lost with the host,
    /// or another one by now. Never for a window whose browser keeps no link.
    fn cut_off(&self, began: Option<u64>) -> bool {
        let stream = self.stream().filter(|_| self.linked);
        stream.is_some_and(|s| s.lost() || s.session().is_some_and(|now| Some(now) != began))
    }

    /// The status row no longer says what the loss of the host cut off.
    fn unsay_lost(&mut self) {
        if (self.lost.take()).is_some_and(|said| said == self.status.text) {
            self.status = Status::default();
        }
    }

    /// What the loss of the host cut off goes on once the stream is live again (19 §3): the
    /// waveform and the playback from where they stopped — unless the playhead was moved since —
    /// and a paused frame is asked for again, as is the check of the file. The picture on screen
    /// stayed.
    fn go_on(&mut self, ctx: &egui::Context) {
        let Some(source) = self.stream().filter(|_| self.linked) else {
            return;
        };
        // The playhead moved is the owner's place.
        self.replay.take_if(|at| *at != self.marks.t);
        let Some(now) = source.session() else {
            // The host is back, and the file is not the one it was: the row says so now.
            let why = source.state().status().filter(|_| !source.lost());
            if let Some(why) = why.filter(|_| self.lost.take().is_some()) {
                self.replay = None;
                self.status = Status::error(why);
            }
            return;
        };
        if self.save.is_none() && self.pass.as_ref().is_some_and(|p| p.cut_off()) {
            // The check of the file for a Save, too, from its start.
            if let Ok(mut file) = self.file.try_lock() {
                file.pass_again(&self.media.input);
                self.pass = file.pass();
            }
        }
        let cut = (self.wave.as_ref()).filter(|_| self.began_on.wave != Some(now));
        let read = cut.and_then(|wave| {
            let peaks = wave.peaks.lock().unwrap_or_else(|p| p.into_inner());
            peaks.clone().filter(|p| p.error.is_some())
        });
        if let Some(mut read) = read {
            read.error = None;
            let upto = read.read;
            self.peaks = (!read.lanes.is_empty()).then_some((read, Some(upto)));
            self.start_wave(ctx);
        }
        let old = self.began_on.frame != Some(now);
        if let Some(why) = self.frame_failed.take_if(|_| old && self.player.is_none()) {
            // Not found in its time on a session that was silent: the host's failure, too.
            self.lost = Some(why);
        }
        if self.lost.is_none() || self.player.is_some() {
            return;
        }
        if self.replay.take().is_some() {
            self.unsay_lost();
            self.play(ctx);
        } else if self.scrub.is_none() {
            self.unsay_lost();
        } else if old {
            self.seek(ctx, self.marks.t);
        }
    }

    /// Content from the stream is on screen: `first`, once. A sound's first peaks are this
    /// and no more: they answer no place asked for.
    fn first_shown(&mut self) {
        let Some(source) = self.stream() else {
            return;
        };
        if !std::mem::replace(&mut self.marked, true) {
            source.mark(Mark::First);
        }
    }

    /// What was asked for is here — a frame, or sound given to the output: `first` once, and
    /// the `ready` an `input` waits for.
    fn shown(&mut self) {
        let Some(source) = self.stream() else {
            return;
        };
        self.first_shown();
        if self.asked.take().is_some() {
            source.mark(Mark::Ready);
            if self.status.text.starts_with(READING) {
                self.status = Status::default();
            }
        }
    }

    /// What was asked for will not come (a decode failed, playback ended): no `ready` for it,
    /// and the read's progress is no longer said.
    fn unasked(&mut self) {
        self.asked = None;
        if self.status.text.starts_with(READING) {
            self.status = Status::default();
        }
    }

    /// While what was asked for takes more than a second to come: how much of the file the
    /// stream has read for it.
    fn reading(&mut self, ctx: &egui::Context) {
        let (Some((at, from)), Some(source)) = (self.asked, self.stream()) else {
            return;
        };
        if at.elapsed() < Duration::from_secs(1) {
            ctx.request_repaint_after(Duration::from_secs(1).saturating_sub(at.elapsed()));
            return;
        }
        let read = source.fetched().total.saturating_sub(from);
        self.status = Status::info(format!("{READING}: {:.1} MB read", read as f64 / 1e6));
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    /// The owner moved the playhead to `t` (a click or drag's end on the timeline, a key): an
    /// `input` on the stats line, at the place in the file that time is at (by its share of the
    /// length: what a far scrub costs is read from there). Its `ready` is the frame there, or
    /// the sound from there once playback goes on.
    fn moved(&mut self, t: f64) {
        // A playback going on from there loops the selection only if `t` is inside it (17 §5).
        self.looped = self.loops_at(t);
        let Some(source) = self.stream() else {
            return;
        };
        let tl = &self.timeline;
        let tick = tl.tick(t).clamp(0, (tl.len() - 1).max(0));
        let at = tl.secs(timeline::source_at(tl.clips(), tick)) / self.media.duration.max(1e-9);
        source.mark(Mark::Input(
            (at.clamp(0.0, 1.0) * source.size() as f64) as u64,
        ));
        // A paused sound shows nothing new for a place: nothing is read for it.
        if !self.audio_only() || self.player.is_some() || self.resume {
            self.asked = Some((Instant::now(), source.fetched().total));
        }
    }

    /// The source frame shown at timeline time `t`: past the picture's last frame (a longer
    /// sound track), the last frame holds.
    fn frame_at(&self, t: f64) -> Tick {
        let tl = &self.timeline;
        let tick = tl.tick(t).clamp(0, (tl.len() - 1).max(0));
        timeline::source_at(tl.clips(), tick).min(self.media.last_frame())
    }

    fn seek(&mut self, ctx: &egui::Context, t: f64) {
        let t = t.clamp(0.0, self.length());
        self.marks.t = t;
        if self.player.is_some() {
            self.player = None;
            self.play(ctx);
        } else if self.scrub.is_some() {
            let key = self.frame_at(t);
            self.want = Some((t, key));
            self.began_on.frame = self.session();
            if let Some(scrub) = &self.scrub {
                scrub.request(t, key);
            }
        }
    }

    /// A seek from the timeline. While a drag is in progress playback pauses and frames are
    /// scrubbed (restarting both decoders and the audio device per mouse move would thrash);
    /// it resumes from the release point.
    fn scrub_to(&mut self, ctx: &egui::Context, t: f64, done: bool) {
        if self.player.take().is_some() {
            self.resume = true;
        }
        if done {
            self.moved(t);
        }
        self.seek(ctx, t);
        if done && std::mem::take(&mut self.resume) {
            self.play(ctx);
        }
    }

    /// The selection a playback may loop (17 §5's A-B loop): one at least [`SHORTEST_LOOP`]
    /// long — a shorter one would start the decoders again every few frames.
    fn loopable(&self) -> Option<(Tick, Tick)> {
        let tl = &self.timeline;
        (self.selection()).filter(|(a, b)| tl.secs(b - a) >= SHORTEST_LOOP - 1e-9)
    }

    /// Whether a playback the owner starts at `t` loops the selection (17 §5's A-B loop): the
    /// loop on and `t` inside a selection that may be looped ([`MediaWindow::loopable`]).
    fn loops_at(&self, t: f64) -> bool {
        let tick = self.timeline.tick(t);
        self.looping && (self.loopable()).is_some_and(|(a, b)| (a..b).contains(&tick))
    }

    /// The selection the running playback plays to and loops (17 §5), while it loops one.
    fn loop_span(&self) -> Option<(Tick, Tick)> {
        self.loopable().filter(|_| self.looped && self.looping)
    }

    /// Where `player` is on the timeline now: its clock, never past its own end — a looped
    /// selection's Out (17 §5), which its picture never passed — nor the timeline's.
    fn clock_of(&self, player: &Player) -> f64 {
        player
            .clock(Instant::now())
            .min(player.end())
            .min(self.length())
    }

    /// The selection was cleared (Esc) or made too short (I / O) while a playback loops it (17
    /// §5): it plays on from the playhead as a whole playback, through `play()` (17 §3 rule 3) —
    /// as Delete leaves it — and no selection made later is looped by it.
    fn unloop(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.looped) {
            return;
        }
        if let Some(player) = self.player.take() {
            self.marks.t = self.clock_of(&player);
            drop(player);
            self.play(ctx);
        }
    }

    /// Space, or the transport's Play: a playback the owner starts, which loops the selection
    /// if it starts inside it ([`MediaWindow::loops_at`]).
    fn start_play(&mut self, ctx: &egui::Context) {
        self.looped = self.loops_at(self.marks.t);
        self.play(ctx);
    }

    /// What a playback from timeline tick `from` reads: the edit list's pieces of the source from
    /// there — to the selection's end while it loops it ([`MediaWindow::loop_span`]) — its
    /// picture at the decode size, its sound the window's audio stream ([`MediaWindow::track`]),
    /// at the window's speed. Every playback — a restart too — is made here.
    fn play_source(&self, from: Tick) -> playback::Source {
        let (tl, media) = (&self.timeline, &self.media);
        let upto = self.loop_span().map_or(tl.len(), |(_, out)| out);
        let pieces: Vec<Piece> = timeline::extract(tl.clips(), from.clamp(0, upto), upto)
            .iter()
            .map(|c| Piece {
                start: media.origin() + tl.secs(c.start),
                len: tl.secs(c.len()),
            })
            .collect();
        // Mono → Stereo pans a mono stream only, as Save does (`ffmpeg.rs:1950-1956`): a stereo
        // stream `#` chose plays as it is.
        let mono = (self.track.and_then(|t| media.probe.tracks.get(t)))
            .is_some_and(|t| t.channels == Some(1));
        playback::Source {
            input: media.input.clone(),
            duration: tl.secs(upto),
            video: self.decode.map(|size| (size, media.fps)),
            audio: self.track,
            pieces,
            stereo: tl.stereo() && mono,
            speed: self.speed,
        }
    }

    /// What the sound is multiplied by: the volume, 0 muted (17 §5).
    fn level(&self) -> f32 {
        match self.muted {
            true => 0.0,
            false => self.volume.load(SeqCst).min(100) as f32 / 100.0,
        }
    }

    /// The playback's gain as [`MediaWindow::level`] says now — at once, no restart (the
    /// volume may have been changed in another window of the run).
    fn sync_gain(&self) {
        if let Some(player) = &self.player {
            player.set_gain(self.level());
        }
    }

    fn play(&mut self, ctx: &egui::Context) {
        // On a remote screen (10 §8, T22) nothing plays here — no frames at the protocol's rate,
        // no sound from this machine's device — whatever asked (Space, the transport, a loop, a
        // seek, a turn or a new decode size restarting it): the window plays it.
        if on_a_remote_screen(ctx) {
            self.status = Status::info(PLAYS_IN_THE_WINDOW);
            return;
        }
        #[cfg(test)]
        {
            self.plays += 1;
        }
        // A playback that loops a selection gone (cleared, made short, an edit's undo): whole
        // from here on, so a selection made later is looped only by one started inside it.
        self.looped &= self.loop_span().is_some();
        let length = self.length();
        let mut from = if self.marks.t >= length - 0.05 {
            0
        } else {
            self.timeline.tick(self.marks.t)
        };
        // Looping the selection, from its start where the playhead is out of it now (an In or
        // an Out set since, while it played).
        if let Some((a, b)) = self.loop_span().filter(|(a, b)| !(*a..*b).contains(&from)) {
            from = a.min(b);
        }
        let t0 = self.timeline.secs(from);
        // A playback that was still owed is this one, or none once the owner pauses it.
        self.replay = None;
        self.began_on.play = self.session();
        let media = &self.media;
        let src = self.play_source(from);
        let waker = ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker.request_repaint());
        crate::debug!(
            "playback starts at {t0:.3} s, frames at {:?}, sound {}",
            src.video.map(|(size, _)| size),
            match src.audio {
                Some(track) => format!("of audio stream {track} to the output"),
                None => "none".to_string(),
            }
        );
        match Player::start(&media.tools, &src, t0, self.level(), self.sink, wake) {
            Ok(player) => {
                self.player = Some(player);
                self.played_from = t0;
                self.status = Status::default();
                if let Some(scrub) = &self.scrub {
                    scrub.supersede();
                }
            }
            Err(e) => {
                self.unasked();
                self.status = Status::error(format!("cannot play: {e:#}"));
            }
        }
    }

    fn pause(&mut self, ctx: &egui::Context) {
        if self.audio_only() {
            // A paused sound shows nothing new for the place: the wait for it is over.
            self.unasked();
        }
        if let Some(player) = self.player.take() {
            self.marks.t = self.clock_of(&player);
            let (shown, dropped) = player.stats();
            crate::debug!(
                "paused at {:.3}: {shown} frames shown, {dropped} dropped",
                self.marks.t
            );
            // The frame on screen is the one at the pause point; a scrub keeps them in step.
            self.seek(ctx, self.marks.t);
        }
    }

    fn pump(&mut self, ctx: &egui::Context) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let pump = player.pump(Instant::now());
        let note = player.audio_note.clone();
        let sounded = player.sounded();
        self.marks.t = pump.position;
        if let Some(frame) = pump.frame {
            self.show_frame(ctx, &frame.rgba, frame.pts, None);
        }
        if sounded && (self.asked.is_some() || !self.marked) && self.audio_only() {
            self.shown();
        }
        if let Some(note) = note {
            // A sound that plays silently gives no sound for the place asked for.
            if self.audio_only() {
                self.unasked();
            }
            self.status = Status::error(format!("{note} — playing without sound"));
        }
        let mut cut = false;
        if let Some(error) = &pump.error {
            self.status = Status::error(format!("playback stopped: {error}"));
            cut = self.cut_off(self.began_on.play);
            self.lost = cut.then(|| self.status.text.clone());
        }
        if pump.ended {
            // Playback is over: nothing more is read for what was asked for.
            self.unasked();
            self.player = None;
            self.marks.t = pump.position;
            // Looping (08 §4a): from the start again — not after a failure, nor after a play
            // that never went on from where it started — or, looping the selection (17 §5),
            // from its In.
            let went_on = pump.position > self.played_from + 1e-3;
            if self.looping && pump.error.is_none() && went_on {
                let start = self.loop_span().map_or(0, |(a, _)| a);
                self.marks.t = self.timeline.secs(start);
                // What the row says (a Save's or an Export's result) stays across the restart.
                let said = std::mem::take(&mut self.status);
                self.play(ctx);
                if self.status.text.is_empty() {
                    self.status = said;
                }
                ctx.request_repaint();
                return;
            }
            // The frame at the end on screen, asked for as a pause asks.
            self.seek(ctx, self.marks.t);
            self.replay = cut.then_some(self.marks.t);
        } else {
            ctx.request_repaint_after(pump.wake_in);
        }
    }

    /// `t` on the timeline's grid (a frame time on video): what the cut will be.
    fn snap(&self, t: f64) -> f64 {
        self.timeline.secs(self.timeline.tick(t))
    }

    /// `I`: the selection starts at the playhead (to the end, or to its Out).
    fn set_in(&mut self) {
        let t = self.snap(self.marks.t);
        if self.marks.out_s.is_some_and(|o| o <= t) {
            self.marks.out_s = None;
        }
        self.marks.in_s = Some(t);
    }

    /// `O`: the selection ends at the playhead (from the start, or from its In).
    fn set_out(&mut self) {
        let t = self.snap(self.marks.t);
        if self.marks.in_s.is_some_and(|i| i >= t) {
            self.marks.in_s = None;
        }
        self.marks.out_s = Some(t);
    }

    /// The selection in timeline ticks, when there is one that is not empty.
    fn selection(&self) -> Option<(Tick, Tick)> {
        if !self.marks.selected() {
            return None;
        }
        let (a, b) = self.marks.range(self.length());
        let (a, b) = (self.timeline.tick(a), self.timeline.tick(b));
        (b > a).then_some((a, b))
    }

    fn view(&self) -> View {
        View {
            at: self.timeline.tick(self.marks.t),
            sel: self.selection(),
        }
    }

    fn restore(&mut self, view: View) {
        self.marks.t = self.timeline.secs(view.at);
        match view.sel {
            Some((a, b)) => {
                self.marks.in_s = Some(self.timeline.secs(a));
                self.marks.out_s = Some(self.timeline.secs(b));
            }
            None => self.marks.clear(),
        }
    }

    /// After the edit list changed: the playhead and selection inside it, playback restarted
    /// from the playhead, or the paused frame there (usually kept: no decode).
    fn edited(&mut self, ctx: &egui::Context) {
        let length = self.length();
        self.marks.t = self.marks.t.clamp(0.0, length);
        if self.marks.in_s.is_some_and(|i| i >= length)
            || self.marks.out_s.is_some_and(|o| o > length)
        {
            self.marks.clear();
        }
        if !self.sync_turn(ctx) {
            self.seek(ctx, self.marks.t);
        }
    }

    /// Whether this window's screen is cells in `ctx`'s backend (X7-video): a video's view in a
    /// terminal — its frame, rows and status row cells, the frame a region. A sound's window and
    /// a preview are egui's still (X6-timeline, X6-preview).
    fn in_cells(&self, ctx: &egui::Context) -> bool {
        super::in_terminal(ctx) && !self.audio_only() && !self.preview
    }

    /// The size frames are decoded at as the view is now: in a terminal (X7-video) the region's
    /// pixels ([`decode_in`]; none laid out yet, or no inside: the least, 2 × 2) — never the
    /// window's; else as ever ([`Media::decode_size`]).
    fn decode_here(&mut self, ctx: &egui::Context) -> Option<(u32, u32)> {
        let shape = self.media.shape().filter(|_| self.in_cells(ctx));
        let Some(shape) = shape else {
            return self.media.decode_size();
        };
        let size = decode_in(shape, self.region_px.unwrap_or((2, 2)));
        self.terminal_decode = Some(size);
        Some(size)
    }

    /// The picture shown as the edit list turns it (VW-orient) — a turn, Undo or Redo across
    /// one, a Restore, Discard — and a file at a revision's turn on screen: when that is not
    /// the turn shown, the input turns ([`Media::set_turn`]); the rectangle — an edit: the
    /// journal keeps it, the close prompt counts it, Export crops by it — turns with the
    /// picture, on the same pixels in the turned frame ([`turned_rect`]); the frame on screen
    /// goes (it was of the old frame: a 180° turn keeps the size but not the pixels), contain /
    /// fill stays but the zoom and the pan start again for the turned size, and the decoders
    /// start again at it, the playhead where it is. True when it did.
    fn sync_turn(&mut self, ctx: &egui::Context) -> bool {
        let want = (self.timeline.turn() + self.shown_turn) % 4;
        if self.audio_only() || self.media.turn() == want {
            return false;
        }
        if let Some(player) = &self.player {
            self.marks.t = self.clock_of(player);
        }
        let quarters = (want + 4 - self.media.turn()) % 4;
        let rect = self.media.video.and_then(|(w, h)| {
            let rect = self.sel.pixels(Vec2::new(w as f32, h as f32))?;
            Some(turned_rect(rect, (w, h), quarters))
        });
        Arc::make_mut(&mut self.media).set_turn(want);
        match rect {
            Some(rect) => self.sel.set(rect),
            None => self.sel.clear(),
        }
        self.view = zoom::View {
            fill: self.view.fill,
            ..zoom::View::default()
        };
        (self.tex, self.frame, self.tex_at, self.map, self.want) = (None, None, None, None, None);
        self.first = None;
        self.frame_failed = None;
        self.decode = self.decode_here(ctx);
        self.decode_wish = None;
        if !self.started {
            return true;
        }
        self.scrub = self.decode.and_then(|size| {
            Scrubber::start_sized(&self.media, size, ctx.clone(), SCRUB_BUDGET, None)
        });
        match self.player.take() {
            Some(_) => {
                // What the row says (the turn's line) stays across the restart, as a loop's.
                let said = std::mem::take(&mut self.status);
                self.play(ctx);
                if self.status.text.is_empty() {
                    self.status = said;
                }
            }
            None => self.seek(ctx, self.marks.t),
        }
        true
    }

    /// `R` / `L` (VW-orient, owner messages 35–38): the picture turned `quarters` quarters
    /// clockwise — an edit, one undo step, shown at once; on a file at a revision, on screen
    /// only. Not while editing is off (a Save holds the edits, or its outcome is unknown), and
    /// not with an ffmpeg that cannot show it (`-display_rotation` came with ffmpeg 6).
    fn turn(&mut self, ctx: &egui::Context, quarters: u8) {
        if self.audio_only() {
            return;
        }
        if let Some(why) = turn_refusal(&self.media) {
            return self.status = Status::error(format!("cannot turn: {why}"));
        }
        let words = match quarters % 4 {
            1 => "turned 90° clockwise",
            2 => "turned 180°",
            _ => "turned 90° counter-clockwise",
        };
        if self.at_revision {
            self.shown_turn = (self.shown_turn + quarters) % 4;
            self.status = Status::info(format!("{words}, on screen only — {AT_A_REVISION}"));
            self.sync_turn(ctx);
            return;
        }
        if !self.editable() {
            return self.status = Status::info(if self.save.is_some() {
                SAVING
            } else {
                EDITING_OFF
            });
        }
        let view = self.view();
        if self
            .timeline
            .set_turn(self.timeline.turn() + quarters, view)
        {
            // Said before Save, where the turn can only be written into the picture.
            self.status = Status::info(match file::holds_a_turn(&self.media) {
                true => words.to_string(),
                false => format!(
                    "{words} — .{} has no field for a turn: Save re-encodes it turned",
                    cut::stem_ext(&self.media.name).1.to_ascii_lowercase()
                ),
            });
            self.edited(ctx);
        }
    }

    fn secs_text(&self, ticks: Tick) -> String {
        format!("{:.2} s", self.timeline.secs(ticks))
    }

    /// Cmd/Ctrl+C: the selection to this window's clipboard.
    fn copy(&mut self) {
        let Some((a, b)) = self.selection() else {
            return self.status = Status::error("select a stretch of the timeline first");
        };
        if let Some(piece) = self.timeline.copy(a, b) {
            self.clipboard = piece;
            self.status = Status::info(format!("copied {}", self.secs_text(b - a)));
        }
    }

    /// Cmd/Ctrl+X (`keep` the cut on the clipboard) or Delete: the selection goes, the gap
    /// closes.
    fn remove(&mut self, ctx: &egui::Context, keep: bool) {
        if !self.editable() {
            return;
        }
        let Some((a, b)) = self.selection() else {
            return self.status = Status::error("select a stretch of the timeline first");
        };
        let view = self.view();
        match self.timeline.cut(a, b, view) {
            Some(piece) => {
                if keep {
                    self.clipboard = piece;
                }
                self.marks.clear();
                self.marks.t = self.timeline.secs(a);
                let what = if keep { "cut" } else { "deleted" };
                self.status = Status::info(format!("{what} {}", self.secs_text(b - a)));
                self.edited(ctx);
            }
            None => {
                self.status = Status::error("the whole timeline cannot be removed");
            }
        }
    }

    /// Cmd/Ctrl+V: the clipboard at the playhead, or over the selection.
    fn paste(&mut self, ctx: &egui::Context) {
        if !self.editable() {
            return;
        }
        if self.clipboard.is_empty() {
            return self.status = Status::error("nothing to paste — copy or cut a stretch first");
        }
        let view = self.view();
        let len = timeline::total(&self.clipboard);
        let piece = self.clipboard.clone();
        let (at, done) = match self.selection() {
            Some((a, b)) => (a, self.timeline.replace(a, b, &piece, view)),
            None => {
                let at = self.timeline.tick(self.marks.t);
                (at, self.timeline.insert(at, &piece, view))
            }
        };
        if done {
            self.marks.clear();
            self.marks.t = self.timeline.secs(at + len);
            self.status = Status::info(format!("pasted {}", self.secs_text(len)));
            self.edited(ctx);
        }
    }

    fn undo(&mut self, ctx: &egui::Context) {
        if !self.editable() {
            return;
        }
        if let Some(view) = self.timeline.undo(self.view()) {
            self.restore(view);
            self.status = Status::info("undone");
            self.edited(ctx);
        }
    }

    fn redo(&mut self, ctx: &egui::Context) {
        if !self.editable() {
            return;
        }
        if let Some(view) = self.timeline.redo(self.view()) {
            self.restore(view);
            self.status = Status::info("redone");
            self.edited(ctx);
        }
    }

    /// `M`: Mono → Stereo on (or off again), as one undo step.
    fn toggle_stereo(&mut self, ctx: &egui::Context) {
        if !self.editable() || !self.media.mono_audio() {
            return;
        }
        let on = !self.timeline.stereo();
        let view = self.view();
        if self.timeline.set_stereo(on, view) {
            self.status = Status::info(if on {
                "mono → stereo: left and right are both the mono channel"
            } else {
                "mono again"
            });
            self.edited(ctx);
        }
    }

    /// Works out how Save and Export render the file, when the window starts without that
    /// (opened by itself, or a preview whose encoder check ran out of time): at once where
    /// nothing has to run; for a video above 8 bits ffmpeg is asked on a thread of its own —
    /// nothing slow runs on a frame (02 §6) — by a run that is stopped when the window goes
    /// and held to [`ENCODER_TIME`]: without an answer by then, Save and Export are planned for
    /// 8-bit output and say so ([`ENCODER_TIMED_OUT`]).
    fn start_planning(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.unplanned) {
            return;
        }
        if !cut::plan_asks_encoder(&self.media.probe, &self.media.name) {
            Arc::make_mut(&mut self.media).plan_with(None);
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (children, cancel) = (Arc::new(preview::Children::default()), Arc::default());
        let (tools, input, waker) = (
            self.media.tools.clone(),
            self.media.input.clone(),
            ctx.clone(),
        );
        let timed = preview::Timed::new(Arc::clone(&cancel), self.clock.clone(), ENCODER_TIME);
        let slot = children.clone();
        std::thread::spawn(move || {
            let answer = match preview::ask_encoder(&tools, &input, &slot, &timed) {
                Ok(takes) => Answer::Takes(takes),
                Err(e) if e.is::<preview::OverTime>() => Answer::TimedOut,
                Err(_) => Answer::Nothing,
            };
            let _ = tx.send(answer);
            waker.request_repaint();
        });
        self.planning = Some(Planning {
            rx,
            children,
            cancel,
        });
    }

    /// The encoder's answer, once it is there: Save and Export are available from then on.
    fn poll_planning(&mut self) {
        let Some(planning) = &self.planning else {
            return;
        };
        let answer = match planning.rx.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => {
                if self.status.text.is_empty() {
                    self.status = Status::info(CHECKING_ENCODER);
                }
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Answer::Nothing,
        };
        self.planning = None;
        let media = Arc::make_mut(&mut self.media);
        match answer {
            Answer::Takes(takes) => media.plan_with(Some(&takes)),
            Answer::Nothing => media.plan_with(None),
            // No answer in its time: planned for what every H.264 encoder takes, and said.
            // Said as what it is: nothing is claimed about what this ffmpeg's encoder can do
            // (the plan's own line for an encoder without 10-bit is taken out).
            Answer::TimedOut => {
                media.plan_with(Some(&std::collections::HashSet::new()));
                let claim = |note: &String| note.contains("libx264");
                media.notes.retain(|note| !claim(note));
                media.notes.push(ENCODER_TIMED_OUT.to_string());
                if let Some((_, _, plan)) = &mut media.plan {
                    plan.notes.retain(|note| !claim(note));
                    plan.notes.push(ENCODER_TIMED_OUT.to_string());
                }
            }
        }
        if self.status.text == CHECKING_ENCODER {
            self.status = Status::default();
        }
    }

    fn start_export(&mut self, ctx: &egui::Context) {
        // Its new file would land beside a file at a revision, in a folder that goes with the
        // window: no place for it either.
        if self.at_revision {
            return self.status = Status::error(format!("cannot export: {AT_A_REVISION}"));
        }
        if self.planning.is_some() {
            return self.status = Status::info(CHECKING_ENCODER);
        }
        if self.busy() {
            return;
        }
        let work = ExportWork::new(&self.media, &self.timeline, &self.marks, self.crop());
        let (in_s, out_s) = work.range();
        if out_s <= in_s {
            self.status = Status::error("Out must be after In");
            return;
        }
        let progress = Arc::new(AtomicU32::new(0));
        let (tx, rx) = mpsc::channel();
        let (media, file, root) = (
            self.media.clone(),
            self.file.clone(),
            self.work_root.clone(),
        );
        let (shared, waker) = (progress.clone(), ctx.clone());
        let mut hold = self.export_hold;
        let stop = Arc::new(cut::Stop::default());
        let theirs = stop.clone();
        std::thread::spawn(move || {
            // A worker that panicked mid-write must not lock the file out of every later
            // Save and Export: its state is the file's own (origin, backup), still valid.
            let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
            let mut progress = |f: f64| {
                shared.store((f * 1000.0) as u32, SeqCst);
                waker.request_repaint();
                if f >= 0.3 {
                    if let Some(d) = hold.take() {
                        // Receipt hook: ffmpeg blocks on its progress pipe meanwhile; a
                        // Cancel ends the hold.
                        let until = Instant::now() + d;
                        while Instant::now() < until && !theirs.cancelled() {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                }
            };
            let result = work.run(&mut file.origin, &media, &root, &mut progress, &theirs);
            let _ = tx.send(result);
            waker.request_repaint();
        });
        self.status = Status::info("exporting…");
        self.job = Some(ExportJob { progress, rx, stop });
    }

    /// The export's Cancel (06 §7.4): its ffmpeg is killed and its local render removed, or
    /// its uploaded temp removed and nothing linked. Once the publishing link has been made it
    /// is too late: the result names the new file.
    fn cancel_export(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        self.status = if job.stop.cancel() {
            Status::info("cancelling the export…")
        } else {
            Status::info("too late to cancel: the export is being published")
        };
    }

    fn start_save(&mut self, ctx: &egui::Context, close_after: bool) {
        if self.at_revision {
            return self.status = Status::error(format!("cannot save: {AT_A_REVISION}"));
        }
        if self.planning.is_some() {
            return self.status = Status::info(CHECKING_ENCODER);
        }
        if self.busy() {
            return;
        }
        if self.stale {
            return self.status = Status::error("editing is off: close and open the file again");
        }
        if !self.can_replace {
            return self.status = Status::error(CANNOT_REPLACE);
        }
        if let Some(why) = &self.save_off {
            return self.status = Status::error(why.clone());
        }
        if let Some(why) = self.save_block() {
            return self.status = Status::error(why);
        }
        if self.left.is_some() {
            return self.status = Status::error(
                "answer the question about the interrupted save's file first (Remove it or Keep it)",
            );
        }
        if !self.unsaved() && !self.unknown {
            return self.status = Status::info("no changes to save");
        }
        let spec = edit_spec(&self.media, &self.timeline, (0, self.timeline.len()), None);
        let only_turn = self.timeline.only_turn();
        let edits = self.edits().text();
        let progress = Arc::new(AtomicU32::new(0));
        let stage: Arc<Mutex<Option<Stage>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (media, file, root, journal) = (
            self.media.clone(),
            self.file.clone(),
            self.work_root.clone(),
            self.journal.clone(),
        );
        let (shared, said, theirs, waker) =
            (progress.clone(), stage.clone(), stop.clone(), ctx.clone());
        // Save writes the edit list; the rectangle is Export's (it stays drawn).
        let saving = if self.crop().is_some() {
            "saving the edit (not the crop: that is Export's)…".to_string()
        } else {
            "saving…".to_string()
        };
        // The first Save of a remote file says, while it renders, how the original is kept.
        let host = self.file_host();
        let first_link = !self.title_is_local() && !self.linked();
        if let Some(player) = self.player.take() {
            self.marks.t = self.clock_of(&player);
        }
        // A generation begun before this Save writes nothing once it takes the journal: the
        // Save's worker keeps the edits itself, first (07 §3).
        self.journal_epoch.fetch_add(1, SeqCst);
        std::thread::spawn(move || {
            // A worker that panicked mid-write must not lock the file out of every later
            // Save and Export: its state is the file's own (origin, backup), still valid.
            let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
            let report = |s: Stage| {
                if let Stage::Rendering(f) = s {
                    shared.store((f * 1000.0) as u32, SeqCst);
                }
                *said.lock().unwrap_or_else(|p| p.into_inner()) = Some(s);
                waker.request_repaint();
            };
            let job = file::Job {
                media: &media,
                spec: &spec,
                only_turn,
                edits,
                work_root: &root,
                journal: &journal,
                stop: &theirs,
                report: &report,
            };
            let result = file.save(&job);
            drop(file);
            // Nothing of the file as opened is held here once the window has the result: a
            // stream's byte server and Source go with the window's own input (07 §9).
            drop(media);
            let _ = tx.send(result);
            waker.request_repaint();
        });
        self.status = if first_link {
            Status::info(file::link_ahead(&host))
        } else {
            Status::info(saving)
        };
        self.save = Some(SaveJob {
            progress,
            rx,
            close_after,
            stop,
            stage,
            host,
            rev: self.journal_rev,
        });
    }

    /// How the file's host is named in what is said (`[user@]host`).
    fn file_host(&self) -> String {
        self.host.clone()
    }

    /// The file is on this machine.
    fn title_is_local(&self) -> bool {
        self.local
    }

    /// A Save of this session kept the original as a link already.
    fn linked(&self) -> bool {
        self.file.try_lock().map(|f| f.has_link()).unwrap_or(false)
    }

    /// Esc during a Save: it stops before its rename (07 §10). A Save waiting for the journal or
    /// for the check sends nothing; one rendering kills ffmpeg; one uploading stops between its
    /// chunks and removes its temp.
    fn stop_save(&mut self) {
        if let Some(save) = &self.save {
            save.stop.store(true, SeqCst);
            self.status = Status::info("stopping the save…");
        }
    }

    // ---- the journal (07 §3) ----

    /// After a Save that landed: nothing it writes is unsaved (no edit is taken while a Save
    /// runs), and the Save's worker retired the journal; nothing is due — unless a crop stays
    /// drawn (Save never writes it): that is kept on its own, in a journal of its own.
    fn saved_journal(&mut self) {
        self.journal_epoch.fetch_add(1, SeqCst);
        self.journal_dir = None;
        self.schedule = Schedule::default();
        self.journal_text = if self.journal_wants() {
            Default::default()
        } else {
            (self.edits().text(), self.evidence_known())
        };
    }

    /// Whether the window's own journal stands in the way of a Restore (07 §3: one window keeps
    /// one journal): `Ok` once there is none — none was made, or the one its edits were kept in
    /// before they were undone (the tick comes 250 ms after a change) is retired here. Retired
    /// only while it holds nothing the window still needs: no edit, no generation on its way to
    /// it or due at once, no Save running, no Restore being taken over, no record of a Save
    /// whose outcome is unknown, no question about an interrupted save's file or answer to one
    /// on its way — else the refusal to say, and nothing changed. The epoch moved first, so a
    /// generation begun before writes nothing; nothing is due after; a removal that fails is
    /// said in a note that stays.
    fn retire_spent_journal(&mut self) -> std::result::Result<(), &'static str> {
        if self.journal_dir.is_none() {
            return Ok(());
        }
        if self.has_edits() {
            return Err("undo or save them first");
        }
        if self.unknown {
            return Err(KEEPS_A_SAVE);
        }
        if self.left.is_some() {
            return Err("answer the question about the interrupted save's file first");
        }
        if !self.no_write_on_its_way()
            || self.save.is_some()
            || self.restoring.is_some()
            || self.answering.is_some()
        {
            return Err(BEING_KEPT);
        }
        let journal = self.journal.clone();
        // Never waited for on the frame: whoever holds it is still writing.
        let mut slot = match journal.try_lock() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(BEING_KEPT),
        };
        if slot.as_ref().is_some_and(|j| j.pending_save().is_some()) {
            return Err(KEEPS_A_SAVE);
        }
        self.journal_epoch.fetch_add(1, SeqCst);
        if let Some(journal) = slot.take() {
            if let Err(e) = journal.remove() {
                self.opened.push(format!(
                    "this window's journal of its undone edits could not be removed ({e:#})"
                ));
            }
        }
        drop(slot);
        self.journal_dir = None;
        self.schedule = Schedule::default();
        Ok(())
    }

    /// After a Save that did not land: its worker kept the edits of revision `rev` in the
    /// journal before anything else (07 §3), so the window says where — unless keeping them is
    /// what failed (no journal, or none with a generation). What came after that revision (the
    /// file's evidence, arrived meanwhile) is written as the next generation at once.
    fn kept_by_save(&mut self, rev: u64) {
        let kept = match self.journal.try_lock() {
            Ok(slot) => slot
                .as_ref()
                .filter(|j| j.current().is_some())
                .map(|j| j.dir().to_path_buf()),
            Err(_) => None,
        };
        let Some(dir) = kept else {
            return;
        };
        self.journal_dir = Some(dir);
        if rev == self.journal_rev {
            self.schedule.kept(rev);
        } else if self.writing.is_none() {
            self.schedule.changed(self.journal_rev, Instant::now());
            self.write_generation(false);
        }
    }

    /// The file's evidence (07 §3 `seen`) is known: the baseline pass has ended well.
    fn evidence_known(&self) -> bool {
        self.pass
            .as_ref()
            .is_some_and(|p| matches!(p.ended(), Some(Ok(_))))
    }

    /// Each pass: a change of the edits (or the file's evidence arriving) schedules the next
    /// generation at most 250 ms later; one that is due is written in the background, one at a
    /// time; a written one is taken. The first edit starts the baseline pass (07 §4.5).
    fn tick_journal(&mut self, ctx: &egui::Context) {
        if self.preview {
            return;
        }
        if let Some(rx) = &self.writing {
            match rx.try_recv() {
                Ok((rev, result)) => {
                    self.writing = None;
                    self.generation_written(rev, result);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.writing = None;
                    self.schedule
                        .failed("its writer ended without a result".to_string());
                }
            }
        }
        if self.has_edits() && self.pass.is_none() && self.save.is_none() {
            if let Ok(mut file) = self.file.try_lock() {
                file.start_pass(&self.media.input);
                self.pass = file.pass();
            }
        }
        let now = Instant::now();
        self.note_edits(now);
        let soon = std::mem::take(&mut self.write_soon);
        #[cfg(test)]
        let held = self.tick_held;
        #[cfg(not(test))]
        let held = false;
        if !held
            && self.save.is_none()
            && self.writing.is_none()
            && (soon || self.schedule.is_due(now))
        {
            self.write_generation(false);
        } else if soon {
            // Not now (a generation on its way, or a Save keeping them itself): next pass.
            self.write_soon = true;
            ctx.request_repaint_after(Duration::from_millis(10));
        }
        if let Some(due) = self.schedule.due() {
            ctx.request_repaint_after(due.saturating_duration_since(now));
        }
        if self.pass.as_ref().is_some_and(|p| p.ended().is_none()) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        // The window waited to go until the newest edits were on disk (07 §3): they are now —
        // or could not be, which the status says — and it goes.
        if self.close_after_kept && self.writing.is_none() && !self.write_soon {
            self.close_after_kept = false;
            if self.status.text == KEEPING_TO_CLOSE {
                self.status = Status::default();
            }
            super::request_close(ctx);
        }
        if self.writing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(10));
        }
    }

    /// The edits (and whether the file's evidence is known) as they are now, against what the
    /// journal was last told: a change counts a revision and schedules the next generation.
    fn note_edits(&mut self, now: Instant) {
        let seen = (self.edits().text(), self.evidence_known());
        if seen != self.journal_text {
            self.journal_text = seen;
            self.journal_rev += 1;
            let kept = self.journal_dir.is_some() || self.writing.is_some();
            if !self.scripted && (kept || self.journal_wants()) {
                self.schedule.changed(self.journal_rev, now);
            }
        }
    }

    /// Edits the journal keeps: unsaved, and nowhere else (no Save As holds them; a window gone
    /// stale after its Save landed holds saved ones).
    fn journal_wants(&self) -> bool {
        self.unsaved_nowhere() && !self.stale && !self.at_revision
    }

    /// The window may go now — unless a generation is being written (or is to be): it stays,
    /// says `keeping the edits…`, and goes once that is on disk (07 §3: written at once, and
    /// waited for, at close — any path out but Discard), never waiting on a frame.
    fn go(&mut self) -> bool {
        if self.discard {
            // Nothing more is written; one on its way is let finish, and the journal removed,
            // off the window ([`MediaWindow::settle_journal`]).
            self.write_soon = false;
            return true;
        }
        if self.writing.is_none() && !self.write_soon {
            return true;
        }
        self.close_after_kept = true;
        self.status = Status::info(KEEPING_TO_CLOSE);
        false
    }

    /// Whether closing must wait for the journal first: edits it keeps whose newest revision is
    /// not in a durable generation yet (or one is on its way). A generation that failed is said
    /// in the status, in the error colour, and closing goes on to its prompt.
    fn keeping_before_close(&self) -> bool {
        if self.preview || self.scripted || !self.journal_wants() {
            return false;
        }
        self.writing.is_some()
            || self.write_soon
            || match self.schedule.status() {
                Keep::Kept => self.journal_dir.is_none(),
                Keep::NotKept(_) => false,
                Keep::Keeping | Keep::Clean => true,
            }
    }

    /// Writes the next generation — now, waiting for it (focus loss, close), or in the
    /// background. The journal is made by the first one.
    fn write_generation(&mut self, wait: bool) {
        // Never for a file at a revision — not even into a journal made before it became one.
        if self.preview
            || self.scripted
            || self.at_revision
            || !(self.journal_dir.is_some() || self.journal_wants())
        {
            return;
        }
        // One at a time: a generation on its way is waited for before the next.
        if let Some(rx) = self.writing.take() {
            if let Ok((rev, result)) = rx.recv() {
                self.generation_written(rev, result);
            }
        }
        let Some((rev, work)) = self.generation() else {
            return;
        };
        if wait {
            let result = work();
            self.generation_written(rev, result);
        } else {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send((rev, work()));
            });
            self.writing = Some(rx);
        }
    }

    /// The next generation, to write: the revision it holds, and the write (the journal made by
    /// the first one). It writes nothing once the journal's epoch has moved past the one it was
    /// made in (a Save started). Made from what the window holds itself — the baseline, the
    /// pass's evidence, where the journals are — never waiting for the file a worker may hold.
    #[allow(clippy::type_complexity)]
    fn generation(
        &mut self,
    ) -> Option<(
        u64,
        Box<dyn FnOnce() -> std::result::Result<Option<PathBuf>, String> + Send>,
    )> {
        let snap = self.snapshot(self.edits());
        let (host, abs, cache) = self.home.clone();
        let fs = self.journal_fs.clone();
        let rev = self.schedule.taking();
        let slot = self.journal.clone();
        let (epochs, epoch) = (self.journal_epoch.clone(), self.journal_epoch.load(SeqCst));
        #[cfg(test)]
        let gate = self.generation_gate.clone();
        let work = move || -> std::result::Result<Option<PathBuf>, String> {
            #[cfg(test)]
            while gate.as_ref().is_some_and(|g| g.load(SeqCst)) {
                std::thread::sleep(Duration::from_millis(2));
            }
            let mut slot = slot.lock().unwrap_or_else(|p| p.into_inner());
            if epochs.load(SeqCst) != epoch {
                return Ok(None);
            }
            if slot.is_none() {
                let made = Journal::create(fs.clone(), &cache, &host, &abs, journal::Kind::Media)
                    .map_err(|e| format!("{e:#}"))?;
                *slot = Some(made);
            }
            let journal = slot.as_mut().expect("made above");
            // A Save whose outcome is unknown holds its record and the generation it names.
            if journal.pending_save().is_some() && journal.current().is_some() {
                return Ok(Some(journal.dir().to_path_buf()));
            }
            journal.publish(&snap).map_err(|e| format!("{e:#}"))?;
            Ok(Some(journal.dir().to_path_buf()))
        };
        Some((rev, Box::new(work)))
    }

    /// A generation of `edits` against the file as the window holds it: its baseline and the
    /// pass's evidence.
    fn snapshot(&self, edits: Edits) -> journal::Snapshot {
        journal::Snapshot {
            baseline: self.baseline,
            seen: match self.pass.as_ref().and_then(|p| p.ended()) {
                Some(Ok(evidence)) => evidence.seen(),
                _ => journal::Seen::Pending,
            },
            edits: edits.text(),
            pastes: Vec::new(),
        }
    }

    /// A generation that holds no edit — the whole source as it is — published beside the
    /// record of a Save whose outcome is unknown when the edits go (Discard, or nothing left
    /// unsaved): the record stays for the next open to reconcile, the edits do not, as the hex
    /// and image windows keep it.
    fn no_edits(&self) -> journal::Snapshot {
        let mut edits = self.edits();
        edits.clips = vec![(0, edits.source)];
        edits.stereo = false;
        edits.crop = None;
        edits.marks = (None, None);
        self.snapshot(edits)
    }

    fn generation_written(
        &mut self,
        rev: u64,
        result: std::result::Result<Option<PathBuf>, String>,
    ) {
        match result {
            Ok(Some(dir)) => {
                self.journal_dir = Some(dir);
                self.schedule.kept(rev);
            }
            // Superseded: what it held is a Save's to keep, or saved.
            Ok(None) => {}
            Err(why) => self.schedule.failed(why),
        }
    }

    /// The window is going (07 §3): with edits written nowhere, they are written once more and
    /// the journal is kept for the next open; a Save's record whose outcome is unknown, or a
    /// question about an interrupted save's file, is kept too; otherwise — or after Discard —
    /// the journal is removed.
    fn settle_journal(&mut self) {
        // A file at a revision kept nothing; nothing an earlier session left is its to remove.
        if self.at_revision {
            return;
        }
        // Discarded (or nothing left to keep) while a generation is on its way: that one writes
        // nothing more once it sees the epoch moved, and the journal goes once it is done — on
        // a thread of its own, never holding the window (07 §3: Discard removes the journal),
        // which the window's opener waits for ([`MediaWindow::settle_after`]).
        let keeps = !self.discard && !self.scripted && self.journal_wants();
        // What the edits leave beside the record of a Save whose outcome is unknown when they
        // go: a generation that holds none.
        let empty = self.no_edits();
        if !keeps && self.left.is_none() && self.answering.is_none() {
            if let Some(rx) = self.writing.take() {
                self.journal_epoch.fetch_add(1, SeqCst);
                let slot = self.journal.clone();
                let end = std::thread::spawn(move || {
                    let _ = rx.recv();
                    let mut slot = slot.lock().unwrap_or_else(|p| p.into_inner());
                    match slot.as_mut() {
                        Some(journal) if journal.pending_save().is_some() => {
                            if let Err(e) = journal.publish(&empty) {
                                eprintln!("sopen: the edits could not be ended: {e:#}");
                            }
                        }
                        Some(_) => {
                            if let Some(journal) = slot.take() {
                                if let Err(e) = journal.remove() {
                                    eprintln!("sopen: the kept edits could not be removed: {e:#}");
                                }
                            }
                        }
                        None => {}
                    }
                });
                self.journal_end.set(end);
                return;
            }
        }
        if let Some(rx) = self.writing.take() {
            let _ = rx.recv();
        }
        // An answer on its way is waited for: what is kept depends on whether it ended the record.
        if let Some(rx) = self.answering.take() {
            if let Ok((Asker::Live, _, Ok(_))) = rx.recv() {
                self.left = None;
            }
        }
        let mut slot = self.journal.lock().unwrap_or_else(|p| p.into_inner());
        // The record tells later whether that Save landed: it stays, with its question — and
        // the edits with it, unless they go (Discard, nothing unsaved): then a generation that
        // holds none takes their place.
        let recorded = slot.as_ref().is_some_and(|j| j.pending_save().is_some());
        if recorded || self.left.is_some() {
            if recorded && !keeps {
                if let Some(Err(e)) = slot.as_mut().map(|j| j.publish(&empty)) {
                    eprintln!("sopen: the edits could not be ended: {e:#}");
                }
            }
            return;
        }
        if !self.discard && !self.scripted && self.journal_wants() {
            drop(slot);
            // The newest edits once more — a first generation too, made now if the journal was
            // not yet (an edit made just before the window went).
            if self.schedule.status() != Keep::Kept || self.journal_dir.is_none() {
                self.write_generation(true);
            }
            return;
        }
        if let Some(journal) = slot.take() {
            if let Err(e) = journal.remove() {
                eprintln!("sopen: the kept edits could not be removed: {e:#}");
            }
        }
    }

    /// What its opener ([`open`], the file browser: [`hosted`]) runs once the window is gone:
    /// `Some(outcome)` once nothing it left is still running — a Save or an Export, printed and
    /// counted, and the end of its journal ([`super::JournalEnd`]) — or `None` while something
    /// is. `true` waits for it.
    fn settle_after(&self) -> Box<dyn FnMut(bool) -> Option<Outcome>> {
        let (outcome, leftover) = (self.outcome.clone(), self.leftover.clone());
        let journal_end = self.journal_end.clone();
        Box::new(move |wait| {
            let mut slot = leftover.lock().unwrap();
            if let Some(job) = slot.as_ref() {
                if !job.settle(wait, &mut outcome.lock().unwrap()) {
                    return None;
                }
                *slot = None;
            }
            if !journal_end.settle(wait) {
                return None;
            }
            Some(outcome.lock().unwrap().clone())
        })
    }

    /// The status row's words for edits written nowhere else (07 §3): `unsaved — keeping…`,
    /// `unsaved — kept at <journal>`, or `unsaved — NOT kept on disk (<why>)`; whether it is an
    /// error.
    fn kept_line(&self) -> (String, bool) {
        let dir = self
            .journal_dir
            .as_deref()
            .map(super::binary::tilde)
            .unwrap_or_default();
        match self.schedule.status() {
            Keep::Clean => (String::new(), false),
            Keep::NotKept(why) => (Keep::NotKept(why).line(&dir), true),
            keep => (keep.line(&dir), false),
        }
    }

    /// Tests: the window ends as a kill ends it — the journal dropped as it is (its lock freed),
    /// nothing written or removed.
    #[cfg(test)]
    fn crash(mut self) {
        if let Some(rx) = self.writing.take() {
            let _ = rx.recv();
        }
        drop(
            self.journal
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take(),
        );
        self.discard = false;
        self.preview = true;
        drop(self);
    }

    // ---- recovery (07 §3, §3.1) ----

    /// At the first pass of a viewer (never a preview, which must not hold another session's
    /// journals): what an earlier session left is listed in the background.
    fn start_recovery(&mut self, ctx: &egui::Context) {
        // Nor for a file at a revision: the look may reconcile a cut-off Save on the file — a
        // write — and nothing of another session is restored there.
        if self.recovery_started || self.preview || self.at_revision {
            return;
        }
        self.recovery_started = true;
        let (tx, rx) = mpsc::channel();
        let (file, ctx) = (self.file.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(file::recover(&file));
            ctx.request_repaint();
        });
        self.recovering = Some(rx);
    }

    fn poll_recovery(&mut self) {
        if let Some(rx) = &self.answering {
            match rx.try_recv() {
                Ok((at, orphan, answer)) => {
                    self.answering = None;
                    self.answered(at, orphan, answer);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.answering = None,
            }
        }
        let Some(rx) = &self.recovering else {
            return;
        };
        match rx.try_recv() {
            Ok(rows) => {
                for row in &rows {
                    if let Row::Note(line) = row {
                        eprintln!("sopen: {line}");
                    }
                }
                self.rows = rows;
                self.recovering = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.recovering = None,
        }
    }

    /// An answer came back: a row's back in its place (its question gone once answered, a
    /// removed temp's row gone); the live question gone once its record ended.
    fn answered(
        &mut self,
        asker: Asker,
        row: Option<Row>,
        answer: std::result::Result<String, String>,
    ) {
        let ok = answer.is_ok();
        match answer {
            Ok(line) => self.status = Status::info(line),
            Err(why) => self.status = Status::error(why),
        }
        match asker {
            Asker::Live if ok => self.left = None,
            Asker::Row(i) if i < self.rows.len() => match row {
                Some(Row::Temp { .. }) if ok => {
                    self.rows.remove(i);
                }
                Some(row) => self.rows[i] = row,
                // Its journal went with the answer.
                None => {
                    self.rows.remove(i);
                }
            },
            _ => {}
        }
    }

    /// Whether a row's buttons may act: not while a Save runs, an answer is on its way or a
    /// Restore is being taken.
    fn rows_free(&self) -> bool {
        self.save.is_none() && self.answering.is_none() && self.restoring.is_none()
    }

    /// No generation of the window's own is on its way (or due at once): Restore takes a
    /// journal over only then — never over one a write is making, nor waiting for it.
    fn no_write_on_its_way(&self) -> bool {
        self.writing.is_none() && !self.write_soon
    }

    /// Restore (07 §3): the row's journal is taken over by this window (on a worker: its folder
    /// is read, and a cut-off Save's record it still holds — one whose outcome could not be told
    /// — ends, the row having named what to check) and its edits applied, unless the window has
    /// edits of its own (`undo or save them first`), the row still asks its question, or they
    /// were made on another timeline than this file's.
    /// A row's or a question's answer writes (Restore takes the journal over, Discard removes
    /// it, Remove it removes a file, Keep it ends the record): not for a file at a revision.
    fn no_answer_here(&mut self) -> bool {
        if self.at_revision {
            self.status = Status::error(format!("cannot answer: {AT_A_REVISION}"));
        }
        self.at_revision
    }

    fn restore_row(&mut self, i: usize) {
        if self.no_answer_here() {
            return;
        }
        if self.has_edits() {
            return self.status = Status::error("undo or save them first");
        }
        if !self.no_write_on_its_way() {
            return self.status = Status::error(BEING_KEPT);
        }
        let Some(Row::Edits { edits, temp, .. }) = self.rows.get(i) else {
            return;
        };
        if temp.is_some() {
            return self.status =
                Status::error("answer the question about the interrupted save's file first");
        }
        let tl = &self.timeline;
        if edits.rate.to_bits() != tl.rate.to_bits() || edits.source != tl.source {
            return self.status = Status::error(
                "these edits were made on another timeline than this file's; not restored",
            );
        }
        // Undone, the window's edits are its own no more and Restore goes ahead (07 §3), the
        // journal they were kept in retired first — only now, past the row's own checks, so a
        // refused Restore removes nothing.
        if let Err(why) = self.retire_spent_journal() {
            return self.status = Status::error(why);
        }
        let Row::Edits { orphan, edits, .. } = self.rows.remove(i) else {
            unreachable!("matched above")
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let adopted = orphan.adopt().and_then(|mut journal| {
                if journal.pending_save().is_some() {
                    journal.clear_save()?;
                }
                Ok(journal)
            });
            let _ = tx.send(adopted.map(|j| (j, edits)).map_err(|e| format!("{e:#}")));
        });
        self.restoring = Some(rx);
        self.status = Status::info("restoring…");
    }

    /// A Restore's journal taken over: its edits are the window's from now on. Installed only
    /// when the window's journal slot is free at once — never waited for on the frame.
    fn poll_restoring(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.restoring else {
            return;
        };
        let slot = self.journal.clone();
        let mut slot = match slot.try_lock() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                ctx.request_repaint_after(Duration::from_millis(10));
                return;
            }
        };
        let taken = match rx.try_recv() {
            Ok(taken) => taken,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("the restore stopped".to_string()),
        };
        self.restoring = None;
        let (adopted, edits) = match taken {
            Ok(taken) => taken,
            Err(why) => return self.status = Status::error(format!("not restored: {why}")),
        };
        self.journal_dir = Some(adopted.dir().to_path_buf());
        *slot = Some(adopted);
        drop(slot);
        let view = self.view();
        let clips = edits
            .clips
            .iter()
            .map(|&(start, end)| Clip { start, end })
            .collect();
        self.timeline.set_clips(clips, view);
        if edits.stereo && self.media.mono_audio() {
            let view = self.view();
            self.timeline.set_stereo(true, view);
        }
        if edits.turn != 0 && self.media.video.is_some() {
            let view = self.view();
            self.timeline.set_turn(edits.turn, view);
        }
        // The picture turned first: the rectangle is in the turned picture's pixels.
        self.sync_turn(ctx);
        if let Some(rect) = edits.crop.filter(|_| self.media.video.is_some()) {
            self.sel.set(rect);
        }
        self.marks.in_s = edits.marks.0.map(|t| self.timeline.secs(t));
        self.marks.out_s = edits.marks.1.map(|t| self.timeline.secs(t));
        self.status = Status::info(format!("restored {}", edits.summary()));
        self.edited(ctx);
    }

    /// Discard: the row's journal is removed, on a worker.
    fn discard_row(&mut self, i: usize) {
        if i >= self.rows.len() || self.no_answer_here() {
            return;
        }
        match self.rows.remove(i) {
            Row::Edits { orphan, .. } | Row::Kept { orphan, .. } => {
                let shown = super::binary::tilde(orphan.dir());
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let answer = orphan
                        .remove()
                        .map(|()| format!("discarded the edits kept at {shown}"))
                        .map_err(|e| format!("{e:#}"));
                    let _ = tx.send((Asker::Discard, None, answer));
                });
                self.answering = Some(rx);
                self.status = Status::info("discarding…");
            }
            other => self.rows.insert(i, other),
        }
    }

    /// Remove it / Keep it on a row's question about an interrupted save's file, answered on a
    /// worker (07 §3.1): Remove it removes only the file the question was about
    /// (`MediaFile::remove_left`, with the row's record reconciled again first), then the record
    /// ends; Keep it ends the record and leaves the file. A failure keeps the question and the
    /// record. The row is the worker's meanwhile, and comes back with the answer.
    fn answer_row(&mut self, i: usize, remove: bool) {
        if i >= self.rows.len() || self.answering.is_some() || self.no_answer_here() {
            return;
        }
        let asks = matches!(
            &self.rows[i],
            Row::Temp { .. } | Row::Edits { temp: Some(_), .. } | Row::Kept { temp: Some(_), .. }
        );
        if !asks {
            return;
        }
        if !remove {
            if let Row::Temp { path, .. } = &self.rows[i] {
                // Beside a save that landed there is no record: asked on this open only.
                self.status =
                    Status::info(format!("kept {path}; it will not be asked about again"));
                self.rows.remove(i);
                return;
            }
        }
        let row = std::mem::replace(&mut self.rows[i], Row::Note("answering…".to_string()));
        let file = self.file.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut row = row;
            let mut file = file.lock().unwrap_or_else(|p| p.into_inner());
            let answer = match &mut row {
                Row::Temp { path, line, seen } => {
                    let left = LeftTemp {
                        path: path.clone(),
                        line: line.clone(),
                        seen: *seen,
                        proven: false,
                    };
                    file.remove_left(&left, None)
                        .map(|()| format!("removed {}", file.origin.show(path)))
                }
                Row::Edits { orphan, temp, .. } | Row::Kept { orphan, temp, .. } => {
                    let left = temp.clone().expect("asks: checked above");
                    let record = match &orphan.save {
                        journal::SaveFile::Intent(intent) => Some((**intent).clone()),
                        _ => None,
                    };
                    let removed = if remove {
                        file.remove_left(&left, record.as_ref())
                    } else {
                        Ok(())
                    };
                    let shown = file.origin.show(&left.path);
                    removed.and_then(|()| {
                        orphan.clear_save()?;
                        *temp = None;
                        Ok(if remove {
                            format!("removed {shown}")
                        } else {
                            format!("kept {shown}; it will not be asked about again")
                        })
                    })
                }
                Row::Note(_) => Ok(String::new()),
            };
            drop(file);
            // Answered, a journal that held only the record and the question (no edit) has
            // nothing left to offer: it goes, and so does its row.
            let row = match row {
                Row::Kept {
                    orphan, temp: None, ..
                } if answer.is_ok() && orphan.holds_no_edit() => {
                    if let Err(e) = orphan.remove() {
                        eprintln!("sopen: {e:#}");
                    }
                    None
                }
                row => Some(row),
            };
            let _ = tx.send((Asker::Row(i), row, answer.map_err(|e| format!("{e:#}"))));
        });
        self.answering = Some(rx);
    }

    /// Remove it / Keep it on the live window's question ([`Saved::Ask`]), on a worker.
    fn answer_live(&mut self, remove: bool) {
        if self.no_answer_here() {
            return;
        }
        let Some(left) = self.left.clone() else {
            return;
        };
        if self.answering.is_some() {
            return;
        }
        let (file, journal) = (self.file.clone(), self.journal.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut file = file.lock().unwrap_or_else(|p| p.into_inner());
            let answer = file
                .answer_left(&left, remove, &journal)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send((Asker::Live, None, answer));
        });
        self.answering = Some(rx);
    }

    /// The recovery rows (07 §3) and the live question: each row's words read whole, its
    /// actions as buttons (Restore, Later, Discard; Remove it, Keep it), disabled while a Save
    /// runs or an answer is on its way.
    fn recovery_ui(&mut self, ui: &mut egui::Ui) {
        enum Act {
            Restore(usize),
            Later(usize),
            Discard(usize),
            Answer(usize, bool),
            Live(bool),
        }
        let mut act = None;
        let free = self.rows_free() && !self.prompt;
        let error = ui.visuals().error_fg_color;
        let text = ui.visuals().text_color();
        let discard_hover =
            |dir: &Path| format!("deletes the kept edits at {}", super::binary::tilde(dir));
        for (i, row) in self.rows.iter().enumerate() {
            ui.horizontal_wrapped(|ui| match row {
                Row::Edits {
                    orphan,
                    line,
                    check,
                    temp,
                    ..
                } => {
                    ui.colored_label(text, line);
                    let (restore, anyway) = match check {
                        journal::Restore::Apply { .. } => (true, false),
                        journal::Restore::Ask => (true, true),
                        _ => (false, false),
                    };
                    let label = if anyway { "Restore anyway" } else { "Restore" };
                    if restore
                        && ui
                            .add_enabled(
                                free && temp.is_none() && self.no_write_on_its_way(),
                                egui::Button::new(label),
                            )
                            .clicked()
                    {
                        act = Some(Act::Restore(i));
                    }
                    if ui.add_enabled(free, egui::Button::new("Later")).clicked() {
                        act = Some(Act::Later(i));
                    }
                    if ui
                        .add_enabled(free && temp.is_none(), egui::Button::new("Discard"))
                        .on_hover_text(discard_hover(orphan.dir()))
                        .clicked()
                    {
                        act = Some(Act::Discard(i));
                    }
                }
                Row::Kept { orphan, line, temp } => {
                    ui.colored_label(text, line);
                    if ui.add_enabled(free, egui::Button::new("Later")).clicked() {
                        act = Some(Act::Later(i));
                    }
                    if ui
                        .add_enabled(free && temp.is_none(), egui::Button::new("Discard"))
                        .on_hover_text(discard_hover(orphan.dir()))
                        .clicked()
                    {
                        act = Some(Act::Discard(i));
                    }
                }
                Row::Temp { line, .. } => {
                    ui.colored_label(error, line);
                    if ui
                        .add_enabled(free, egui::Button::new("Remove it"))
                        .clicked()
                    {
                        act = Some(Act::Answer(i, true));
                    }
                    if ui.add_enabled(free, egui::Button::new("Keep it")).clicked() {
                        act = Some(Act::Answer(i, false));
                    }
                }
                Row::Note(line) => {
                    ui.colored_label(text, line);
                }
            });
            // A row's question about an interrupted save's file, under its own line.
            if let Row::Edits {
                temp: Some(left), ..
            }
            | Row::Kept {
                temp: Some(left), ..
            } = row
            {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(error, &left.line);
                    if ui
                        .add_enabled(free, egui::Button::new("Remove it"))
                        .clicked()
                    {
                        act = Some(Act::Answer(i, true));
                    }
                    if ui.add_enabled(free, egui::Button::new("Keep it")).clicked() {
                        act = Some(Act::Answer(i, false));
                    }
                });
            }
        }
        if let Some(left) = &self.left {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(error, &left.line);
                if ui
                    .add_enabled(free, egui::Button::new("Remove it"))
                    .clicked()
                {
                    act = Some(Act::Live(true));
                }
                if ui.add_enabled(free, egui::Button::new("Keep it")).clicked() {
                    act = Some(Act::Live(false));
                }
            });
        }
        match act {
            Some(Act::Restore(i)) => self.restore_row(i),
            // Later: the journal stays for the next open; its lock is let go.
            Some(Act::Later(i)) => {
                self.rows.remove(i);
            }
            Some(Act::Discard(i)) => self.discard_row(i),
            Some(Act::Answer(i, remove)) => self.answer_row(i, remove),
            Some(Act::Live(remove)) => self.answer_live(remove),
            None => {}
        }
    }

    // ---- Save As (07 §7) ----

    /// Opens the Save As modal over the edit; `close_after`: the window closes once it lands.
    fn open_save_as(&mut self, close_after: bool) {
        if self.save_as.is_some() || self.busy() || self.preview {
            return;
        }
        if self.at_revision {
            return self.status = Status::error(format!("cannot save: {AT_A_REVISION}"));
        }
        if self.planning.is_some() {
            return self.status = Status::info(CHECKING_ENCODER);
        }
        if self.media.plan.is_none() {
            return self.status =
                Status::error(format!("Save As cannot render {}", self.media.name));
        }
        if !self.unsaved() {
            return self.status = Status::info("no changes to save");
        }
        let spec = edit_spec(&self.media, &self.timeline, (0, self.timeline.len()), None);
        let name = save_as_name(&self.media, &self.media.name);
        let size = save_as::Size::About(file::estimate_size(&self.media, &spec));
        let producer = file::MediaProducer {
            media: self.media.clone(),
            spec,
            work_root: self.work_root.clone(),
            hold: save_as_hold(),
            held: self.save_as_held.clone(),
            #[cfg(test)]
            before_copy: None,
        };
        let job = save_as::Job {
            name,
            size,
            rate: self.stream().and_then(|s| s.rate()),
            producer: Box::new(producer),
        };
        let folder = self
            .save_as_folder
            .clone()
            .unwrap_or_else(super::binary::download_dir);
        #[cfg(test)]
        let chooser: Box<dyn super::binary::Chooser> = match &self.chooser {
            Some(make) => make(),
            None => Box::new(super::binary::NativeChooser),
        };
        #[cfg(not(test))]
        let chooser: Box<dyn super::binary::Chooser> = Box::new(super::binary::NativeChooser);
        if let Some(player) = self.player.take() {
            self.marks.t = self.clock_of(&player);
        }
        let modal = SaveAs::new(job, &folder, chooser);
        self.save_as = Some((modal, close_after, self.edits().text()));
    }

    /// The Save As modal's pass while it is open: a save that landed puts the edits somewhere,
    /// as a Save copy does (07 §7 "What it counts as").
    fn show_save_as(&mut self, ctx: &egui::Context) {
        let Some((modal, close_after, edits)) = self.save_as.as_mut() else {
            return;
        };
        // Where Save As starts writing is the modal's pass: a file at a revision has none — a
        // modal not writing yet goes (one already writing finishes).
        if self.at_revision && !modal.busy() {
            self.save_as = None;
            return;
        }
        let ended = modal.show(ctx);
        let (close_after, edits) = (*close_after, edits.clone());
        match ended {
            Some(save_as::Ended::Saved { line, notes, .. }) => {
                self.save_as = None;
                self.copied = Some(edits);
                self.status = Status::info(line);
                self.pending_notices = Some(notes.clone());
                if close_after && notes.is_empty() && !self.unsaved_nowhere() {
                    self.close_ok = true;
                    super::request_close(ctx);
                }
            }
            Some(save_as::Ended::Closed) => self.save_as = None,
            None => {}
        }
    }

    /// `SOPEN_SAVE_AS` in a window (a receipt): once the state is on screen and what an earlier
    /// session left is listed, the Save As modal opens on that folder and its Save is pressed.
    fn save_as_receipt(&mut self, ctx: &egui::Context) {
        if self.save_as_hook.is_none()
            || !self.painted
            || self.planning.is_some()
            || self.unplanned
            || self.recovering.is_some()
        {
            return;
        }
        self.save_as_folder = self.save_as_hook.take();
        self.open_save_as(false);
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
        });
    }

    fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else {
            return;
        };
        // A worker that ended without a word (it panicked) is a failure, said as one.
        let result = match job.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("the export stopped without a result"))
            }
        };
        self.job = None;
        let (status, shown) = report_export(result, &mut self.outcome.lock().unwrap());
        self.status = status;
        // The plan's notes are on screen from the start; show only what is new.
        let new: Vec<String> = shown
            .into_iter()
            .filter(|n| !self.media.notes.contains(n))
            .collect();
        self.pending_notices = Some(new);
        if std::mem::take(&mut self.close_when_done) {
            self.close_ok = true;
            super::request_close(ctx);
        }
    }

    /// The new file a save landed: the window plays it, unedited (the edit list, its history
    /// and the clipboard were ranges of the old one).
    fn reload(&mut self, ctx: &egui::Context, media: Media) {
        let t = self.marks.t;
        self.player = None;
        self.scrub = None;
        self.wave = None;
        self.columns = None;
        self.tex_at = None;
        self.frame_failed = None;
        self.want = None;
        self.timeline = Timeline::new(media.rate(), media.ticks());
        self.clipboard.clear();
        self.marks = Marks::default();
        // The stream `#` chose stays (Save maps every one, in order), where the file has it; else
        // the saved file's first pick — Save maps filter outputs with no `-disposition`, and
        // ffmpeg (8.0.1, 9.1) marks the first of them, so the pick can move.
        let chosen = (self.track).filter(|t| Some(*t) != self.media.probe.first_pick());
        let streams = media.probe.tracks.len();
        self.track = (chosen.filter(|t| *t < streams)).or(media.probe.first_pick());
        self.media = Arc::new(media);
        // Another file's frames from here: no key of the one before is theirs (X7-video).
        self.made = made();
        self.start_decoders(ctx);
        self.seek(ctx, t);
    }

    fn poll_save(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.save else {
            return;
        };
        // A worker that ended without a word (it panicked) is a failure, said as one: the edits
        // stay and the window is usable again.
        let result = match job.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("the save stopped without a result"))
            }
        };
        let job = self.save.take().expect("checked above");
        let (status, shown) = report_save(&result, &mut self.outcome.lock().unwrap(), &job.host);
        self.status = status;
        self.pending_notices = Some(shown);
        let mut landed_clean = false;
        let landed = matches!(
            result,
            Ok(Saved::Written { .. } | Saved::FoundLanded { .. })
        );
        // The worker is done with the file: what it learnt is the window's now.
        if let Ok(file) = self.file.try_lock() {
            self.save_off = file.save_off();
            self.pass = file.pass();
            self.baseline = file.origin.at.fingerprint();
        }
        if matches!(
            result,
            Ok(Saved::Written { .. } | Saved::FoundLanded { .. })
        ) {
            // The view set's receipt (08 D25), whatever the window does next.
            self.saves_landed += 1;
        }
        match result {
            Ok(Saved::Written { media, notes, .. }) => {
                self.unknown = false;
                match *media {
                    Ok(media) => self.reload(ctx, media),
                    Err(_) => self.stale = true,
                }
                landed_clean = notes.is_empty();
                self.saved_journal();
            }
            Ok(Saved::FoundLanded { media, .. }) => {
                self.unknown = false;
                match media.map(|m| *m) {
                    Some(Ok(media)) => self.reload(ctx, media),
                    _ => self.stale = true,
                }
                landed_clean = true;
                self.saved_journal();
            }
            Ok(Saved::Ask(left)) => {
                self.left = Some(left);
                self.kept_by_save(job.rev);
            }
            // The record cannot tell how that Save went: it stays, named, and so does the
            // generation it rendered — no edit is made until a Save tells it (07 §3.1: landed
            // means every edit in the journal is in the file). Save As, Discard and closing stay.
            Ok(Saved::Unresolved { .. }) => self.kept_by_save(job.rev),
            Ok(Saved::Refused { .. } | Saved::Stopped { .. }) => self.kept_by_save(job.rev),
            Err(e) if crate::remote::is_outcome_unknown(&e) => {
                self.unknown = true;
                self.kept_by_save(job.rev);
            }
            Err(_) => self.kept_by_save(job.rev),
        }
        let waited = std::mem::take(&mut self.close_when_saved);
        if (job.close_after && landed_clean) || (waited && !self.unsaved()) {
            self.close_ok = true;
            super::request_close(ctx);
        } else if job.close_after && landed {
            // It landed with a note (a turn kept as Matroska's roll, the ends checked above 256
            // MiB, …): the window stays for it to be read, the prompt never comes back, and the
            // next close asks only about what is still unsaved (the image window's rule).
        } else if job.close_after || waited {
            // Closing was asked for, but the save did not land: ask what to do.
            self.prompt = true;
        }
    }

    /// Cmd/Ctrl+C, X and V (egui-winit hands them over as events, never as key presses) and
    /// the key-ups that end a held one — not while a text field has the keyboard or the prompt
    /// is up. A Cmd/Ctrl+V whose press sent nothing (the system clipboard was empty) is
    /// recognised at its V key-up: this window's clipboard is its own.
    fn clipboard(&mut self, ctx: &egui::Context) {
        let off = self.prompt || self.save_as.is_some() || ctx.text_edit_focused();
        let events: Vec<egui::Event> = ctx.input(|i| {
            i.events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        egui::Event::Copy
                            | egui::Event::Cut
                            | egui::Event::Paste(_)
                            | egui::Event::PasteImage(_)
                            | egui::Event::Key { .. }
                            | egui::Event::WindowFocused(false)
                            | egui::Event::ModifiersChanged(_)
                    )
                })
                .cloned()
                .collect()
        });
        for event in events {
            match event {
                egui::Event::Key {
                    key: Key::V,
                    pressed: true,
                    ..
                } => self.v_down = true,
                egui::Event::Key {
                    key: Key::V,
                    pressed: false,
                    ..
                } => {
                    let swallowed = !self.v_down && !self.pasted;
                    if self.held == Some(Held::Paste) {
                        self.held = None;
                    }
                    self.v_down = false;
                    self.pasted = false;
                    if swallowed && !off {
                        self.paste(ctx);
                    }
                }
                egui::Event::Key {
                    key: Key::X | Key::Cut,
                    pressed: false,
                    ..
                } => {
                    if self.held == Some(Held::Cut) {
                        self.held = None;
                    }
                }
                egui::Event::Key { .. } => {}
                egui::Event::WindowFocused(_) => self.held = None,
                egui::Event::ModifiersChanged(mods) => {
                    if !mods.command {
                        self.held = None;
                    }
                }
                egui::Event::Copy => {
                    if !off {
                        self.copy();
                    }
                }
                egui::Event::Cut => {
                    if !off && self.held != Some(Held::Cut) {
                        self.remove(ctx, true);
                        self.held = Some(Held::Cut);
                    }
                }
                egui::Event::Paste(_) | egui::Event::PasteImage(_) => {
                    self.pasted = true;
                    if !off && self.held != Some(Held::Paste) {
                        self.paste(ctx);
                        self.held = Some(Held::Paste);
                    }
                }
                _ => {}
            }
        }
    }

    /// Full screen on or off (08 §4a). Not while a row asks something: its answer is on the
    /// rows full screen hides.
    fn set_full(&mut self, on: bool) {
        if on && !self.rows_free_of_questions() {
            self.status = Status::info("answer the row above first");
            return;
        }
        self.full = on;
        self.span &= on;
        self.pointer_moved = None;
    }

    /// No row asks anything: no earlier session's journal, no interrupted Save's file.
    fn rows_free_of_questions(&self) -> bool {
        self.rows.is_empty() && self.left.is_none()
    }

    /// 08 §4a: frames decoded at the size they are shown — full screen or zoomed, as wide as the
    /// frame is drawn in device pixels, never wider than the source; else at most 1280 wide, as
    /// ever. A new size waits for the view to rest ([`DECODE_REST`], no button down): the
    /// decoders start again at it, the playhead where it is, the frame on screen until the new
    /// one comes. A size a terminal chose (X7-video: the window after the switch back, 10 §7.2,
    /// the same window) is never the window's: it is replaced at once — from the first pass, the
    /// frame not drawn yet included — with no rest's wait, a playback's sound going on
    /// ([`MediaWindow::redecode_keeping_sound`]).
    fn follow_decode(&mut self, ctx: &egui::Context) {
        let terminal = self.decode.is_some() && self.decode == self.terminal_decode;
        let Some((w, h)) = self.media.video else {
            return;
        };
        let wanted = match (self.map, self.full || !self.view.fitted()) {
            (Some(map), true) => {
                playback::decode_shown(w, h, map.disp.width() * ctx.pixels_per_point())
            }
            (Some(_), false) => playback::decode_size(w, h),
            (None, _) if terminal => playback::decode_size(w, h),
            (None, _) => return,
        };
        if terminal {
            // The window's from here on, whatever happens next: its own changes wait the rest.
            self.terminal_decode = None;
        }
        if Some(wanted) == self.decode {
            self.decode_wish = None;
            return;
        }
        if terminal {
            self.decode_wish = None;
            return self.redecode_keeping_sound(ctx, wanted);
        }
        let now = Instant::now();
        let since = match self.decode_wish {
            Some((size, since)) if size == wanted => since,
            _ => {
                self.decode_wish = Some((wanted, now));
                now
            }
        };
        let rested = now.saturating_duration_since(since);
        if rested < DECODE_REST || ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(DECODE_REST.saturating_sub(rested));
            return;
        }
        self.decode_wish = None;
        self.redecode(ctx, wanted);
    }

    /// The decoders started again at `size` ([`MediaWindow::follow_decode`]).
    fn redecode(&mut self, ctx: &egui::Context, size: (u32, u32)) {
        crate::debug!(
            "decode size {}×{} → {}×{}",
            self.decode.unwrap_or_default().0,
            self.decode.unwrap_or_default().1,
            size.0,
            size.1
        );
        self.decode = Some(size);
        self.scrub = Scrubber::start_sized(&self.media, size, ctx.clone(), SCRUB_BUDGET, None);
        match self.player.take() {
            Some(player) => {
                self.marks.t = self.clock_of(&player);
                self.play(ctx);
            }
            None => {
                // The frame on screen is not the one asked for at this size: ready again once
                // it is.
                self.tex_at = None;
                self.seek(ctx, self.marks.t);
            }
        }
    }

    /// [`MediaWindow::redecode`] with a playback's sound going on (X7-video): its picture alone
    /// decoded again at `size` from where its clock is ([`Player::restart_video`]), the audio
    /// output not opened again — so the switch between a terminal and the window, and a
    /// terminal's resize, leave no gap in the sound. Paused, as [`MediaWindow::redecode`]; a
    /// picture that cannot be decoded again starts the playback again there.
    fn redecode_keeping_sound(&mut self, ctx: &egui::Context, size: (u32, u32)) {
        let Some(clock) = (self.player.as_ref()).map(|p| self.clock_of(p)) else {
            return self.redecode(ctx, size);
        };
        crate::debug!(
            "decode size {:?} → {}×{}, the sound going on",
            self.decode,
            size.0,
            size.1
        );
        self.decode = Some(size);
        self.scrub = Scrubber::start_sized(&self.media, size, ctx.clone(), SCRUB_BUDGET, None);
        let from = self.timeline.tick(clock).clamp(0, self.timeline.len());
        let (src, t0) = (self.play_source(from), self.timeline.secs(from));
        let waker = ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker.request_repaint());
        let restarted = match self.player.as_mut() {
            Some(player) => player.restart_video(&self.media.tools, &src, t0, wake),
            None => Ok(()),
        };
        if let Err(e) = restarted {
            crate::debug!("the picture could not be decoded again ({e:#}): playback starts again");
            self.player = None;
            self.marks.t = clock;
            self.play(ctx);
        }
    }

    /// [`MediaWindow::follow_decode`] in a terminal (X7-video): frames decoded at the region's
    /// pixels ([`decode_in`]), never at the window's — a size the terminal did not choose (the
    /// window's, before the switch back) is replaced at once; a resize's waits for the same rest
    /// ([`DECODE_REST`]); either way a playback's sound goes on
    /// ([`MediaWindow::redecode_keeping_sound`]). A frame with no inside keeps what it decodes at.
    fn follow_decode_cells(&mut self, ctx: &egui::Context) {
        let (Some(shape), Some(room)) = (self.media.shape(), self.region_px) else {
            return;
        };
        let wanted = decode_in(shape, room);
        if Some(wanted) == self.decode {
            self.decode_wish = None;
            self.terminal_decode = self.decode;
            return;
        }
        if self.decode != self.terminal_decode {
            self.decode_wish = None;
            self.terminal_decode = Some(wanted);
            return self.redecode_keeping_sound(ctx, wanted);
        }
        let now = Instant::now();
        let since = match self.decode_wish {
            Some((size, since)) if size == wanted => since,
            _ => {
                self.decode_wish = Some((wanted, now));
                now
            }
        };
        let rested = now.saturating_duration_since(since);
        if rested < DECODE_REST || ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(DECODE_REST.saturating_sub(rested));
            return;
        }
        self.decode_wish = None;
        self.terminal_decode = Some(wanted);
        self.redecode_keeping_sound(ctx, wanted);
    }

    /// A video's view in a terminal (X7-video; 10 §8 "Video"), as the image's (TP-kitty): from
    /// the bottom its F-key row (none while hosted), its status row, the rows to read whole, the
    /// row [`CROP_AND_CUT_IN_THE_WINDOW`] and the transport row in cells; an earlier session's
    /// rows as the window has them (egui's, X6-media2); over them the frame titled `Video Edit`,
    /// black inside, the frame on screen a region of its pixels ([`MediaWindow::frame_cells`]).
    /// Full screen (`F`, 08 §4a): the frame's region the whole room but the status row. The
    /// first pass starts the decoders once the region's size is known: never at the window's.
    fn cells_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, full: bool) {
        let screen = super::term::screen::of(ctx);
        super::own_keys_with(
            ui,
            super::chrome::MEDIA_KEYS,
            || key_lines(true, true),
            !full,
        );
        self.status_cells(ui, screen);
        if !full {
            let (warn, error) = (ui.visuals().warn_fg_color, ui.visuals().error_fg_color);
            let notes = (!self.media.notes.is_empty())
                .then(|| format!("Save / Export: {}", self.media.notes.join("; ")));
            let lines: Vec<(String, Color32)> = (notes.into_iter().map(|n| (n, warn)))
                .chain((self.opened.iter().chain(&self.notices)).map(|n| (n.clone(), error)))
                .collect();
            if !lines.is_empty() {
                super::image::disclosure_cells(ui, &lines);
            }
            egui::Panel::bottom("crop-and-cut")
                .frame(egui::Frame::NONE)
                .show_separator_line(false)
                .resizable(false)
                .exact_size(super::chrome::CELL.y)
                .show(ui, |ui| {
                    super::chrome::status_cells(ui, &Status::info(CROP_AND_CUT_IN_THE_WINDOW))
                });
            self.transport_cells(ui, ctx);
            if !self.rows.is_empty() || self.left.is_some() {
                egui::Panel::top("recovery").show(ui, |ui| {
                    self.recovery_ui(ui);
                    ui.add_space(2.0);
                });
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.frame_cells(ui, full));
        if !self.started {
            self.started = true;
            self.decode = self.decode_here(ctx);
            self.start_planning(ctx);
            self.start_decoders(ctx);
            self.seek(ctx, self.marks.t);
            ctx.request_repaint();
        }
    }

    /// The frame in cells (X7-video): `Video Edit` around a black inside — none full screen — and
    /// the frame on screen a [`super::cells::video`] region filling the inside, which the
    /// terminal fits with its aspect kept; where there is no frame to show, why (in the error
    /// colour) or `decoding…`, centred. Keeps the region's pixels, the decode size.
    fn frame_cells(&mut self, ui: &mut egui::Ui, full: bool) {
        use super::cells::{self, Buffer, Cells, Grid, Pen};
        let p = super::chrome::PALETTE;
        let grid = Grid::over(ui.max_rect());
        let all = grid.all();
        let mut buf = Buffer::empty(all);
        let inner = match full {
            true => all,
            false => cells::frame(&mut buf, all, VIDEO_TITLE, true),
        };
        cells::fill(&mut buf, inner, Pen::new(p.text, p.picture_back));
        let said = match (&self.frame_failed, &self.frame) {
            (Some(why), _) => Some((why.clone(), p.error)),
            (None, None) => Some(("decoding…".to_string(), p.dim)),
            (None, Some(_)) => None,
        };
        if let Some((text, colour)) = said.as_ref().filter(|_| !inner.is_empty()) {
            let room = usize::from(inner.width);
            let rows = super::browser::ops::dialog::wrap(text, room);
            let shown = rows.len().min(usize::from(inner.height));
            let top = inner.y + (inner.height - shown as u16) / 2;
            for (y, row) in (top..).zip(rows.iter().take(shown)) {
                let w = cells::width(row).min(room) as u16;
                let x = inner.x + (inner.width - w) / 2;
                cells::put(&mut buf, x, y, row, room, Pen::new(*colour, p.picture_back));
            }
        }
        let painter = ui.painter_at(grid.rect(all));
        cells::paint(&painter, grid.origin, &buf, None);
        let cell =
            super::term::pictures::cell_of(ui.ctx()).unwrap_or(super::term::pictures::CELL_PX);
        let px = |n: u16, c: u16| u32::from(n) * u32::from(c);
        self.region_px =
            (!inner.is_empty()).then(|| (px(inner.width, cell.0), px(inner.height, cell.1)));
        if said.is_none() && !inner.is_empty() {
            if let Some(frame) = self.terminal_frame() {
                let at = Cells::new(inner.x, inner.y, inner.width, inner.height);
                cells::video(&painter, grid.origin, at, frame);
            }
        }
        if self.frame.is_some() || self.frame_failed.is_some() {
            self.painted = true;
        }
    }

    /// The transport row in cells (X7-video): `Play` or `Pause` as a key's label (a click is
    /// Space), the clock line ([`transport_text`]) after it, and a running export's or save's
    /// progress at the row's end.
    fn transport_cells(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use super::cells::{self, Buffer, Grid, Pen};
        let p = super::chrome::PALETTE;
        let playing = self.player.is_some();
        let progress = match (&self.job, &self.save) {
            (Some(job), _) => Some(format!(
                "exporting {:.0} %",
                job.progress.load(SeqCst) as f32 / 10.0
            )),
            (_, Some(save)) => Some(save_stage_text(
                *save.stage.lock().unwrap_or_else(|p| p.into_inner()),
                save.progress.load(SeqCst),
            )),
            _ => None,
        };
        let line = transport_text(&self.marks, self.length());
        let clicked = egui::Panel::bottom("transport")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .resizable(false)
            .exact_size(super::chrome::CELL.y)
            .show(ui, |ui| {
                let wide = cells::ambiguous_wide(ui.ctx());
                let grid = Grid::over(ui.max_rect());
                let mut buf = Buffer::empty(grid.all());
                cells::fill(&mut buf, grid.all(), Pen::new(p.text, p.back));
                // Fixed width: Play ↔ Pause must not move the clock line.
                let label = if playing { " Pause " } else { " Play  " };
                let key = Pen::new(p.key_text, p.key_back);
                let taken = cells::put(&mut buf, 1, 0, label, usize::from(grid.cols), key) as u16;
                let end = match &progress {
                    Some(text) => {
                        let w = cells::width_in(text, wide) as u16;
                        let at = grid.cols.saturating_sub(w + 1);
                        cells::put_in(
                            &mut buf,
                            at,
                            0,
                            text,
                            usize::from(w),
                            Pen::new(p.text, p.back),
                            wide,
                        );
                        at.saturating_sub(1)
                    }
                    None => grid.cols.saturating_sub(1),
                };
                let from = 1 + taken + 2;
                let room = usize::from(end.saturating_sub(from));
                let shown = cells::fit_start_in(&line, room, wide);
                cells::put_in(
                    &mut buf,
                    from,
                    0,
                    &shown,
                    room,
                    Pen::new(p.text, p.back),
                    wide,
                );
                cells::paint(
                    &ui.painter_at(grid.rect(grid.all())),
                    grid.origin,
                    &buf,
                    None,
                );
                let button = grid.rect(cells::Cells::new(1, 0, taken, 1));
                ui.interact(button, ui.scope_id().with("play"), Sense::click())
                    .clicked()
            })
            .inner;
        if clicked && self.started {
            match playing {
                true => self.pause(ctx),
                false => self.start_play(ctx),
            }
        }
    }

    /// The status row in cells (X7-video), as the image's (TP-kitty): one line of parts, `·`
    /// between — on a remote screen the screen's line first ([`super::term::screen::InForce::
    /// line`]: nothing else says it, 10 §8), then the status text (the audio note, a Save's
    /// result, [`PLAYS_IN_THE_WINDOW`]), what the file is ([`MediaWindow::about`]), the speed and
    /// the volume where they are not the file's ([`MediaWindow::playing_words`], 17 §6), the
    /// rectangle and the unsaved edits with where they are kept — each part in its own colour:
    /// the screen's line in the text's, never the error's; a local screen's is not named.
    fn status_cells(&self, ui: &mut egui::Ui, screen: Option<super::term::screen::InForce>) {
        let p = super::chrome::PALETTE;
        let mut parts: Vec<(String, Color32)> = vec![];
        if let Some(screen) = screen.filter(|s| s.remote()) {
            parts.push((screen.line(), p.text));
        }
        if !self.status.text.is_empty() {
            let colour = if self.status.error { p.error } else { p.text };
            parts.push((self.status.text.clone(), colour));
        }
        parts.push((self.about(), p.text));
        // The speed and the volume (17 §6), where they are not as the file is.
        parts.extend(self.playing_words().into_iter().map(|w| (w, p.text)));
        if let Some([x, y, w, h]) = self.crop() {
            parts.push((format!("crop {x},{y} {w}×{h}"), p.text));
        }
        if self.has_edits() {
            parts.push((self.unsaved_words(), p.text));
            let (kept, bad) = self.kept_line();
            if !kept.is_empty() {
                parts.push((kept, if bad { p.error } else { p.text }));
            }
        }
        egui::Panel::bottom("status")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .resizable(false)
            .exact_size(super::chrome::CELL.y)
            .show(ui, |ui| parts_row(ui, &parts));
    }

    fn keys(&mut self, ctx: &egui::Context) {
        use super::{command_key, plain_key};
        // The Save As modal has the keys while it is up (its Esc, its Enter).
        if self.prompt || self.save_as.is_some() {
            return;
        }
        // `F` and Esc leave full screen before any other Esc meaning (08 §4a): an export or a
        // Save goes on, the rectangle and the selection stay. A video's, in a terminal too
        // (X7-video: its frame the whole terminal but its status row).
        let here = !self.audio_only();
        if here && zoom::pressed_once(ctx, Key::F, egui::Modifiers::NONE) {
            self.set_full(!self.full);
        } else if self.full && plain_key(ctx, Key::Escape) {
            // The span first (17 §4), then full screen.
            match self.span {
                true => self.span = false,
                false => self.set_full(false),
            }
        }
        // `Shift+F`: a video's full screen over every display, and back to the window's own (17
        // §4) — not a sound's, which has no picture.
        let span = here
            .then(|| super::display::span_key(ctx, self.span))
            .flatten();
        match span {
            Some(SpanKey::On(said)) => {
                self.set_full(true);
                self.span = self.full;
                if self.span {
                    self.status = said;
                }
            }
            Some(SpanKey::Off) => self.span = false,
            Some(SpanKey::Said(said)) => self.status = said,
            None => {}
        }
        // `N` / `Shift+N`: the window, or a video's full screen, to the next / previous display
        // (17 §4) — a sound's window too, which has no full screen.
        if let Some(said) = super::display::keys_with(ctx, here && self.full, self.span) {
            self.status = said;
        }
        // Shift+L (mpv's loop-file key; `L` alone is a turn's, VW-orient) — before any plain L,
        // which egui's own match would take it for.
        if zoom::pressed_once(ctx, Key::L, egui::Modifiers::SHIFT) {
            self.looping = !self.looping;
            // A playback looping the selection plays on past its Out from here (17 §5).
            let cut_at_out = self.looped && !self.looping;
            if let Some(player) = self.player.take_if(|_| cut_at_out) {
                self.marks.t = self.clock_of(&player);
                drop(player);
                self.play(ctx);
            }
            self.status = Status::info(match self.looping {
                true => "loop on",
                false => "loop off",
            });
        }
        // `R` / `L` turn the picture a quarter (VW-orient) — exactly these: Shift+L is the
        // loop, Cmd/Ctrl or Alt with them another key, and a held key turns once. A video's, in
        // a terminal too (X7-video: its frame decoded turned, as in the window).
        if here && zoom::pressed_once(ctx, Key::R, egui::Modifiers::NONE) {
            self.turn(ctx, 1);
        }
        if here && zoom::pressed_once(ctx, Key::L, egui::Modifiers::NONE) {
            self.turn(ctx, 3);
        }
        // `0` contain ↔ fill, `A` 100 % — and 1 in a window of its own (08 D12, D24) — `+` / `-`
        // a step (08 §4a). Not in a span: it shows the whole picture.
        let room = self.room.filter(|_| !self.span);
        if let (Some(room), Some(shape)) = (room, self.media.shape()) {
            let one = !super::hosted(ctx);
            zoom::keys(ctx, &mut self.view, room, shape, one);
        }
        // Save As before Cmd/Ctrl+S: egui's shortcut check takes Alt+Cmd/Ctrl+S for that too.
        if save_as::pressed(ctx) {
            self.open_save_as(false);
        }
        if plain_key(ctx, Key::Space) {
            if self.player.is_some() {
                self.pause(ctx);
            } else {
                self.start_play(ctx);
            }
        }
        if plain_key(ctx, Key::I) {
            self.set_in();
        }
        if plain_key(ctx, Key::O) {
            self.set_out();
        }
        if plain_key(ctx, Key::E) {
            self.start_export(ctx);
        }
        if command_key(ctx, Key::Z, true) {
            self.redo(ctx);
        } else if command_key(ctx, Key::Z, false) {
            self.undo(ctx);
        }
        // F5 is PC Shell's Save, as Cmd/Ctrl+S (the image and hex windows' rule) — F5 alone,
        // never with a modifier (04 §3).
        if command_key(ctx, Key::S, false) || super::fkey_alone(ctx, Key::F5) {
            self.start_save(ctx, false);
        }
        if plain_key(ctx, Key::Delete) || plain_key(ctx, Key::Backspace) {
            self.remove(ctx, false);
        }
        // `M` exactly — Shift+M is the mute (17 §5) — and a held one toggles once.
        if zoom::pressed_once(ctx, Key::M, egui::Modifiers::NONE) {
            self.toggle_stereo(ctx);
        }
        // Esc: a running export's Cancel first, then a running Save's stop, then the crop
        // rectangle, then the selection (with none of them, the browser around a hosted window
        // takes it to leave).
        if self.job.is_some() && plain_key(ctx, Key::Escape) {
            self.cancel_export();
        } else if self.save.is_some() && plain_key(ctx, Key::Escape) {
            self.stop_save();
        } else if self.sel.is_set() && self.editable() && plain_key(ctx, Key::Escape) {
            // (Not while editing is off: Esc is then what it is without a rectangle.)
            self.sel.clear();
        } else if self.marks.selected() && plain_key(ctx, Key::Escape) {
            self.marks.clear();
        }
        let tick = 1.0 / self.timeline.rate;
        let fine = if self.audio_only() { 0.01 } else { tick };
        let step = |ctx: &egui::Context, key| {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, key)) {
                Some(5.0)
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, key)) {
                Some(fine)
            } else if plain_key(ctx, key) {
                Some(1.0)
            } else {
                None
            }
        };
        if let Some(s) = step(ctx, Key::ArrowLeft) {
            let t = (self.marks.t - s).clamp(0.0, self.length());
            self.moved(t);
            self.seek(ctx, t);
        }
        if let Some(s) = step(ctx, Key::ArrowRight) {
            let t = (self.marks.t + s).clamp(0.0, self.length());
            self.moved(t);
            self.seek(ctx, t);
        }
        self.player_keys(ctx);
        // The selection a playback loops cleared (Esc) or made too short (I / O) by this pass's
        // keys: it plays on from the playhead (17 §5). (A key that started it again — Delete, an
        // undo — went through `play()`, which dropped the loop already.)
        if self.looped && self.loop_span().is_none() {
            self.unloop(ctx);
        }
    }

    /// The player's keys (17 §5, PL-transport), each with exactly its modifiers: ↑ / ↓ the volume
    /// (a held key steps on), Shift+M the mute, PgUp / PgDn the chapters, Home / End the first
    /// and the last frame, and the speed's typed characters ([`typed_of`], [`SPEED_KEYS`]) — and
    /// `#`, typed too, the next audio stream (PL-tracks).
    fn player_keys(&mut self, ctx: &egui::Context) {
        let none = egui::Modifiers::NONE;
        let presses =
            |key: Key| std::iter::from_fn(move || zoom::exactly(ctx, key, none).then_some(()));
        let volume = presses(Key::ArrowUp).count() as i64 - presses(Key::ArrowDown).count() as i64;
        if volume != 0 {
            self.step_volume(ctx, volume);
        }
        if zoom::pressed_once(ctx, Key::M, egui::Modifiers::SHIFT) {
            self.toggle_mute(ctx);
        }
        for _ in presses(Key::PageUp) {
            self.chapter(ctx, false);
        }
        for _ in presses(Key::PageDown) {
            self.chapter(ctx, true);
        }
        if zoom::exactly(ctx, Key::Home, none) {
            self.jump(ctx, 0.0, None);
        }
        if zoom::exactly(ctx, Key::End, none) {
            self.stop_at_the_end(ctx);
        }
        // `<` / `>` (17 §5): the folder's previous / next video or sound, which the window's host
        // opens — on a remote screen too (nothing plays there either).
        for c in typed_steps(ctx) {
            self.step = Some(if c == '>' { 1 } else { -1 });
        }
        for c in typed_of(ctx, &SPEED_KEYS) {
            let speed = match c {
                '[' => self.speed * 0.9,
                ']' => self.speed * 1.1,
                '{' => self.speed * 0.5,
                '}' => self.speed * 2.0,
                _ => 1.0,
            };
            self.set_speed(ctx, speed);
        }
        for _ in typed_of(ctx, &TRACK_KEYS) {
            self.next_track(ctx);
        }
    }

    /// Whether a key that changes what is heard has nothing to change here (17 §6): on a remote
    /// screen nothing plays — it says so, as Space does, and changes nothing.
    fn plays_elsewhere(&mut self, ctx: &egui::Context) -> bool {
        let remote = on_a_remote_screen(ctx);
        if remote {
            self.status = Status::info(PLAYS_IN_THE_WINDOW);
        }
        remote
    }

    /// ↑ / ↓: the run's volume `steps` × 5 % up (down where negative), 0–100 %, heard at once.
    fn step_volume(&mut self, ctx: &egui::Context, steps: i64) {
        if self.plays_elsewhere(ctx) {
            return;
        }
        let now = i64::from(self.volume.load(SeqCst));
        let next = (now + steps * VOLUME_STEP).clamp(0, 100) as u32;
        self.volume.store(next, SeqCst);
        self.sync_gain();
        self.status = Status::info(match self.muted {
            true => format!("volume {next} % — muted"),
            false => format!("volume {next} %"),
        });
    }

    /// Shift+M: the sound muted, or heard again at the volume — at once.
    fn toggle_mute(&mut self, ctx: &egui::Context) {
        if self.plays_elsewhere(ctx) {
            return;
        }
        self.muted = !self.muted;
        self.sync_gain();
        self.status = Status::info(match self.muted {
            true => "muted".to_string(),
            false => format!("volume {} %", self.volume.load(SeqCst)),
        });
    }

    /// The speed `speed` (within 0.25×–4×): a playback starts again at the playhead through
    /// [`MediaWindow::play`] (17 §3 rule 3), the status row says it after. A key that leaves it
    /// as it is (`}` at 4×, `\` at 1×) only says it: no restart, no gap in the sound.
    fn set_speed(&mut self, ctx: &egui::Context, speed: f64) {
        if self.plays_elsewhere(ctx) {
            return;
        }
        let speed = playback::speed_within(speed);
        let changed = speed != self.speed;
        self.speed = speed;
        if let Some(player) = self.player.take_if(|_| changed) {
            self.marks.t = self.clock_of(&player);
            drop(player);
            self.play(ctx);
            if self.player.is_none() {
                // It could not start again: what is said is why.
                return;
            }
        }
        self.status = Status::info(speed_words(self.speed));
    }

    /// `#` (17 §5): the next audio stream in file order, around the end — this window's
    /// ([`MediaWindow::track`]), no edit. A playback starts again at the playhead through
    /// [`MediaWindow::play`] (17 §3 rule 3), as a speed does, and plays it; paused, nothing
    /// starts: the next Space plays it. The status row says it after; a file with one stream or
    /// none says so and changes nothing. On a remote screen nothing plays: said, nothing changed.
    fn next_track(&mut self, ctx: &egui::Context) {
        if self.plays_elsewhere(ctx) {
            return;
        }
        let streams = self.media.probe.tracks.len();
        if streams < 2 {
            self.status = Status::info(match streams {
                0 => NO_AUDIO_TRACK,
                _ => ONE_AUDIO_TRACK,
            });
            return;
        }
        let track = self.track.map_or(0, |t| (t + 1) % streams);
        self.track = Some(track);
        if let Some(player) = self.player.take() {
            self.marks.t = self.clock_of(&player);
            drop(player);
            self.play(ctx);
            if self.player.is_none() {
                // It could not start again: what is said is why.
                return;
            }
        }
        self.status = Status::info(track_words(&self.media.probe.tracks, track, true));
    }

    /// The file's chapters on the timeline (17 §3 rule 2), in its order: each one's start —
    /// its source time, the first tick at or after it; one that starts before the file's first
    /// sample (an MP3's encoder delay puts the file's start after a chapter at 0) starts at it,
    /// tick 0 — at every place that tick plays ([`timeline::places`]: none where it was removed),
    /// with its title; one a tick: of those at one tick, the one that starts last, which is the
    /// one playing there.
    fn chapters(&self) -> Vec<(Tick, Option<String>)> {
        let (tl, origin) = (&self.timeline, self.media.origin());
        let mut out: Vec<(Tick, f64, Option<String>)> = Vec::new();
        for c in &self.media.probe.chapters {
            let Some(start) = c.start else { continue };
            let tick = (((start - origin) * tl.rate - 1e-6).ceil() as Tick).max(0);
            let places = timeline::places(tl.clips(), tick);
            out.extend(places.into_iter().map(|at| (at, start, c.title.clone())));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        out.dedup_by_key(|(at, ..)| *at);
        out.into_iter().map(|(at, _, title)| (at, title)).collect()
    }

    /// PgDn (`next`) or PgUp: the next chapter on the timeline, or back to the start of the one
    /// the playhead is in — the one before it within [`CHAPTER_BACK`] of its start — named on the
    /// status row; before the first, the start; past the last, as End. A file with none: 60 s on
    /// (past the end, as End) or back.
    fn chapter(&mut self, ctx: &egui::Context, next: bool) {
        let list = self.chapters();
        if list.is_empty() {
            let step = if next {
                NO_CHAPTERS_STEP
            } else {
                -NO_CHAPTERS_STEP
            };
            let t = self.marks.t + step;
            // On past the end: as End, as past the last chapter.
            if next && t >= self.length() {
                return self.stop_at_the_end(ctx);
            }
            return self.jump(ctx, t, None);
        }
        let here = self.timeline.tick(self.marks.t);
        let target = match next {
            true => list.iter().position(|(at, _)| *at > here),
            false => match list.iter().rposition(|(at, _)| *at <= here) {
                Some(k) if self.marks.t - self.timeline.secs(list[k].0) > CHAPTER_BACK => Some(k),
                Some(k) => k.checked_sub(1),
                None => None,
            },
        };
        let words = |k: usize| {
            let n = format!("chapter {}/{}", k + 1, list.len());
            match &list[k].1 {
                Some(title) => format!("{n} — {title}"),
                None => n,
            }
        };
        match target {
            Some(k) => self.jump(ctx, self.timeline.secs(list[k].0), Some(words(k))),
            None if next => self.stop_at_the_end(ctx),
            None => {
                let first = (list[0].0 == 0).then(|| words(0));
                self.jump(ctx, 0.0, first)
            }
        }
    }

    /// The playhead to `t` by a key (PgUp / PgDn, Home) as ← / → move it — a playback goes on
    /// from there — and `said` on the status row after it (unless the playback could not start
    /// again: then why).
    fn jump(&mut self, ctx: &egui::Context, t: f64, said: Option<String>) {
        let t = t.clamp(0.0, self.length());
        let playing = self.player.is_some();
        self.moved(t);
        self.seek(ctx, t);
        if let Some(said) = said.filter(|_| !playing || self.player.is_some()) {
            self.status = Status::info(said);
        }
    }

    /// What the file's place is kept under ([`resume::Key`]): its host, its path, and its size and
    /// modification time as opened (or as its last Save left them).
    fn resume_key(&self) -> resume::Key {
        resume::Key {
            host: self.home.0.clone(),
            path: self.home.1.clone(),
            size: self.baseline.size,
            mtime: self.baseline.mtime,
        }
    }

    /// Resume (17 §5): once the decoders run and what an earlier session left is listed, the
    /// file goes to where it was left — paused there, said `resumed at 12:34 · Home: from the
    /// start` — unless a row asks something (an earlier session's journal, an interrupted Save's
    /// file: they ask first), it is a file at a revision, or the owner played or moved it
    /// already. Looked for once; where the playhead is then is the window's own place.
    fn resume_once(&mut self, ctx: &egui::Context) {
        let listed = self.at_revision || (self.recovery_started && self.recovering.is_none());
        if self.opened_at.is_some() || !self.started || self.preview || !listed {
            return;
        }
        if let Some((dir, writes)) = resume::offered(ctx).filter(|_| self.resume_dir.is_none()) {
            (self.resume_dir, self.resume_read_only) = (Some(dir), !writes);
        }
        let untouched = self.player.is_none() && self.marks.t == 0.0;
        let free = untouched && !self.at_revision && self.rows_free_of_questions();
        let now = std::time::SystemTime::now();
        let at = (self.resume_dir.as_deref().filter(|_| free))
            .and_then(|dir| resume::read(dir, &self.resume_key(), self.media.duration, now));
        // Its place in the source, where the timeline plays it (none where it was removed).
        let tl = &self.timeline;
        let place = at.and_then(|at| timeline::places(tl.clips(), tl.tick(at)).first().copied());
        let Some(tick) = place else {
            self.opened_at = Some(self.marks.t);
            return;
        };
        let t = tl.secs(tick);
        let said = format!("resumed at {} · Home: from the start", resume::clock(t));
        self.jump(ctx, t, Some(said));
        self.opened_at = Some(self.marks.t);
    }

    /// The file's place kept for the next open (17 §5) — the window closing, or its file
    /// replaced by `<` / `>` or a drop: where the playhead is, in the source's seconds, if the
    /// owner moved it since the window put it there; one within 5 s of either end forgets the
    /// file. Never for a preview, a file at a revision, a file that could not be shown, or a
    /// scripted run (its playhead is its state's).
    fn keep_place(&self) {
        let (Some(dir), Some(opened)) = (&self.resume_dir, self.opened_at) else {
            return;
        };
        let read_only = self.scripted || self.resume_read_only;
        if read_only || self.preview || self.at_revision || self.failed.is_some() {
            return;
        }
        let t = match &self.player {
            Some(player) => self.clock_of(player),
            None => self.marks.t,
        };
        if t == opened {
            return;
        }
        let tl = &self.timeline;
        let tick = tl.tick(t).clamp(0, tl.len());
        let source = tl.secs(timeline::source_at(tl.clips(), tick));
        let at = resume::worth(source, self.media.duration).then_some(source);
        let now = std::time::SystemTime::now();
        if let Err(e) = resume::write(dir, &self.resume_key(), at, now) {
            crate::debug!("the place is not kept: {e:#}");
        }
    }

    /// End (and PgDn past the last chapter): the last frame, where playback stops — played from
    /// there it would end at once, and a loop would take it to the start.
    fn stop_at_the_end(&mut self, ctx: &egui::Context) {
        let last = self.timeline.secs((self.timeline.len() - 1).max(0));
        if self.player.take().is_some() && self.audio_only() {
            // As a pause: a stopped sound waits for nothing new at its place.
            self.unasked();
        }
        self.moved(last);
        self.seek(ctx, last);
    }

    /// The stretches of the timeline (seconds) whose source the waveform's decode has not read
    /// yet: none once it is complete or has failed.
    fn unread(&self) -> Vec<(f64, f64)> {
        let Some(wave) = &self.wave else {
            return Vec::new();
        };
        let read = match wave.peaks.lock().unwrap().as_ref() {
            Some(p) if !p.complete && p.error.is_none() => p.read,
            Some(_) => return Vec::new(),
            None => 0.0,
        };
        let tl = &self.timeline;
        let from = tl.tick((read - self.media.origin()).max(0.0));
        let mut at = 0;
        let mut out = Vec::new();
        for c in tl.clips() {
            let start = c.start.max(from);
            if start < c.end {
                out.push((tl.secs(at + start - c.start), tl.secs(at + c.len())));
            }
            at += c.len();
        }
        out
    }

    /// The waveform's columns for the timeline as it is now (from the peaks so far; no decode).
    fn wave_columns(&mut self, width: usize, lanes: usize) -> Option<Vec<Vec<[f32; 2]>>> {
        let shared = self.wave.as_ref()?.peaks.clone();
        let guard = shared.lock().unwrap();
        let peaks = guard.as_ref()?;
        let key = (self.timeline.rev(), peaks.version, width, lanes);
        if let Some((k, cols)) = &self.columns {
            if *k == key {
                return Some(cols.clone());
            }
        }
        let cols = wave::columns(peaks, &self.timeline, width, lanes);
        drop(guard);
        self.columns = Some((key, cols.clone()));
        Some(cols)
    }

    /// The timeline: selection, waveform lanes (audio), clip boundaries, markers, playhead.
    /// A click moves the playhead and clears the selection; a drag selects, the playhead
    /// following the pointer (so the frame there shows). Returns a seek and whether the gesture
    /// ended.
    fn timeline(&mut self, ui: &mut egui::Ui, height: f32, waveform: bool) -> Option<(f64, bool)> {
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), height),
            Sense::click_and_drag(),
        );
        self.timeline_rect = Some(rect);
        let p = super::chrome::PALETTE;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.timeline);
        let duration = self.length().max(1e-6);
        let x_of = |t: f64| rect.left() + (t / duration) as f32 * rect.width();
        let (in_s, out_s) = self.marks.range(duration);
        if self.marks.selected() {
            let span = Rect::from_x_y_ranges(x_of(in_s)..=x_of(out_s), rect.y_range());
            painter.rect_filled(span, 0.0, p.span);
        }
        let font = super::chrome::font();
        if waveform {
            let lanes = if self.timeline.stereo() {
                2
            } else {
                self.media.lanes().max(1)
            };
            let width = rect.width().max(1.0) as usize;
            if let Some(cols) = self.wave_columns(width, lanes) {
                paint_wave(&painter, rect, &cols, self.media.lane_names(), &font);
                // What the decode has not reached yet lies under a dim band (06 §7.4): through
                // the edit list, wherever that part of the source is on the timeline. On the
                // black timeline the band is a hatch in the skin's dim colour.
                for (a, b) in self.unread() {
                    let (a, b) = (x_of(a), x_of(b));
                    let mut x = a;
                    while x <= b {
                        painter.line_segment(
                            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                            Stroke::new(1.0, p.dim),
                        );
                        x += UNREAD_HATCH;
                    }
                }
            } else {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "reading the waveform…",
                    font.clone(),
                    p.dim,
                );
            }
            // A decode that failed is said where the waveform is, not drawn as silence.
            let failed = self.wave.as_ref().and_then(|w| {
                w.peaks
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|p| p.error.clone())
            });
            if let Some(why) = failed {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("cannot read the waveform: {why}"),
                    font.clone(),
                    p.error,
                );
            }
        }
        // Where the edits joined pieces of the source.
        for start in timeline::starts(self.timeline.clips()).into_iter().skip(1) {
            let x = x_of(self.timeline.secs(start));
            painter.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0, p.dim),
            );
        }
        // Each marker's line, and its label laid out (measured, not counted): right of the
        // line, left of it where the right would leave the timeline. When In's and Out's
        // labels would still meet (a narrow selection, either end), In's goes left of its
        // line if there is room, else Out's drops to a second row — the timeline's height
        // never changes for it.
        let row = ui
            .text_style_height(&egui::TextStyle::Body)
            .max(super::chrome::CELL.y);
        let place = |x: f64, label: &str| -> Rect {
            let galley = painter.layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
            let w = galley.size().x;
            let x = x_of(x);
            let left = x + 3.0 + w > rect.right() && x - 3.0 - w >= rect.left();
            let x0 = if left { x - 3.0 - w } else { x + 3.0 };
            Rect::from_min_size(Pos2::new(x0, rect.top() + 2.0), Vec2::new(w, row))
        };
        let flip_left = |r: Rect, x: f64| -> Rect {
            let x = x_of(x);
            Rect::from_min_size(Pos2::new(x - 3.0 - r.width(), r.top()), r.size())
        };
        let in_label = self
            .marks
            .in_s
            .map(|i| (i, format!("In {}", clock_text(i))));
        let out_label = self
            .marks
            .out_s
            .map(|o| (o, format!("Out {}", clock_text(o))));
        let mut in_rect = in_label.as_ref().map(|(i, l)| place(*i, l));
        let mut out_rect = out_label.as_ref().map(|(o, l)| place(*o, l));
        if let (Some((i, _)), Some(ir), Some(or)) = (&in_label, in_rect, out_rect) {
            if ir.intersects(or) {
                let left = flip_left(ir, *i);
                if left.left() >= rect.left() && !left.intersects(or) {
                    in_rect = Some(left);
                } else {
                    out_rect = Some(or.translate(Vec2::new(0.0, row)));
                }
            }
        }
        for (mark, color, at) in [
            (in_label.zip(in_rect), p.mark_in, self.marks.in_s),
            (out_label.zip(out_rect), p.mark_out, self.marks.out_s),
        ] {
            let (Some(((_, label), r)), Some(t)) = (mark, at) else {
                continue;
            };
            let x = x_of(t);
            painter.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(2.0, color),
            );
            painter.text(r.min, egui::Align2::LEFT_TOP, label, font.clone(), color);
        }
        let playhead = x_of(self.marks.t);
        painter.line_segment(
            [
                Pos2::new(playhead, rect.top()),
                Pos2::new(playhead, rect.bottom()),
            ],
            Stroke::new(2.0, p.playhead),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let at =
            |p: Pos2| f64::from(((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0)) * duration;
        if resp.drag_started() {
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .or(resp.interact_pointer_pos());
            self.drag = origin.map(at);
        }
        let pointer = resp.interact_pointer_pos();
        if let (Some(anchor), Some(p)) = (self.drag, pointer) {
            if resp.dragged() || resp.drag_stopped() {
                let t = at(p);
                let tl = &self.timeline;
                let snap = |t: f64| tl.secs(tl.tick(t));
                self.marks.in_s = Some(snap(anchor.min(t)));
                self.marks.out_s = Some(snap(anchor.max(t)));
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
            let t = pointer.map_or(self.marks.t, at);
            return Some((t, true));
        }
        if resp.clicked() {
            self.marks.clear();
            if let Some(p) = pointer {
                return Some((at(p), true));
            }
        }
        if resp.dragged() {
            if let Some(p) = pointer {
                return Some((at(p), false));
            }
        }
        None
    }

    fn transport(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let editable = self.editable();
        ui.horizontal_wrapped(|ui| {
            let playing = self.player.is_some();
            // Fixed width: "Play" ↔ "Pause" must not reflow the row.
            let play = egui::Button::new(if playing { "Pause" } else { "Play" })
                .min_size(Vec2::new(64.0, 0.0));
            if ui.add(play).on_hover_text("Space").clicked() {
                if playing {
                    self.pause(&ctx);
                } else {
                    self.start_play(&ctx);
                }
            }
            if ui
                .button("In  I")
                .on_hover_text("the selection starts at the playhead")
                .clicked()
            {
                self.set_in();
            }
            if ui
                .button("Out  O")
                .on_hover_text("the selection ends at the playhead")
                .clicked()
            {
                self.set_out();
            }
            if !self.audio_only()
                && ui
                    .add_enabled(
                        editable && self.crop().is_some(),
                        egui::Button::new("Clear rect"),
                    )
                    .on_hover_text("Esc")
                    .clicked()
            {
                self.sel.clear();
            }
            ui.separator();
            if ui
                .add_enabled(
                    editable && self.timeline.can_undo(),
                    egui::Button::new("Undo"),
                )
                .on_hover_text("⌘/Ctrl+Z")
                .clicked()
            {
                self.undo(&ctx);
            }
            if ui
                .add_enabled(
                    editable && self.timeline.can_redo(),
                    egui::Button::new("Redo"),
                )
                .on_hover_text("⇧⌘/Shift+Ctrl+Z")
                .clicked()
            {
                self.redo(&ctx);
            }
            if self.media.mono_audio() {
                let on = self.timeline.stereo();
                let button = ui.add_enabled_ui(editable, |ui| {
                    super::chrome::choice(ui, on, "Mono → Stereo  M").on_hover_text(
                        "the output's left and right are both the mono channel (Save writes a \
                         stereo file)",
                    )
                });
                if button.inner.clicked() {
                    self.toggle_stereo(&ctx);
                }
            }
            ui.separator();
            let planning = self.planning.is_some();
            let busy = self.busy() || planning;
            // A file at a revision has no place to be saved (03 §6.3): Save, Save As and Export
            // off, with that reason on hover before any other.
            let here = !self.at_revision;
            let save_ok = here
                && (editable || self.unknown)
                && !busy
                && (self.unsaved() || self.unknown)
                && self.can_replace
                && self.save_off.is_none()
                && self.left.is_none()
                && self.save_block().is_none();
            let why = if !here {
                AT_A_REVISION.to_string()
            } else if planning {
                CHECKING_ENCODER.to_string()
            } else if !self.can_replace {
                CANNOT_REPLACE.to_string()
            } else if let Some(why) = &self.save_off {
                why.clone()
            } else if let Some(why) = self.save_block() {
                why
            } else if busy {
                "a save or export is running".to_string()
            } else if self.left.is_some() {
                "answer the question about the interrupted save's file first".to_string()
            } else {
                "no changes to save".to_string()
            };
            let backup = if self.local {
                "after a local backup"
            } else {
                "keeping the original beside it as a hard link"
            };
            if ui
                .add_enabled(save_ok, egui::Button::new("Save"))
                .on_hover_text(format!(
                    "⌘/Ctrl+S or F5 — writes the edit ({}) over the original {backup}; the crop \
                     rectangle is Export's, not Save's",
                    file::save_words(&self.media, self.timeline.only_turn())
                ))
                .on_disabled_hover_text(why)
                .clicked()
            {
                self.start_save(&ctx, false);
            }
            let save_as_ok = here && !busy && self.unsaved() && self.media.plan.is_some();
            if ui
                .add_enabled(save_as_ok, egui::Button::new("Save As…"))
                .on_hover_text("⌥⌘/Alt+Ctrl+S or F7 — renders the edit into a new local file")
                .on_disabled_hover_text(if !here {
                    AT_A_REVISION
                } else if busy {
                    "a save or export is running"
                } else {
                    "no changes to save"
                })
                .clicked()
            {
                self.open_save_as(false);
            }
            if ui
                .add_enabled(here && !busy, egui::Button::new("Export  E"))
                .on_hover_text(
                    "re-encode In–Out of the timeline (and the crop) into a new file next to \
                     the original",
                )
                .on_disabled_hover_text(if !here {
                    AT_A_REVISION
                } else if planning {
                    CHECKING_ENCODER
                } else {
                    "a save or export is running"
                })
                .clicked()
            {
                self.start_export(&ctx);
            }
        });
        // The clock line has a row of its own, always there and always one line — cut with "…"
        // (whole on hover) where the window is too narrow (a portrait clip makes a narrow
        // window); in the buttons' wrapping row it broke mid-text. A running export or save
        // shows its spinner and progress at the row's end, no taller than the row: a row that
        // came and went with it would move the frame under the pointer.
        let progress = match (&self.job, &self.save) {
            (Some(job), _) => Some(format!(
                "exporting {:.0} %",
                job.progress.load(SeqCst) as f32 / 10.0
            )),
            (_, Some(save)) => Some(save_stage_text(
                *save.stage.lock().unwrap_or_else(|p| p.into_inner()),
                save.progress.load(SeqCst),
            )),
            _ => None,
        };
        let line = egui::RichText::new(transport_text(&self.marks, self.length())).monospace();
        ui.horizontal(|ui| {
            ui.set_min_height(ui.spacing().interact_size.y);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.job.is_some()
                    && ui
                        .add(egui::Button::new("Cancel"))
                        .on_hover_text("Esc — stops the export; nothing is published")
                        .clicked()
                {
                    self.cancel_export();
                }
                if self.save.is_some()
                    && ui
                        .add(egui::Button::new("Stop"))
                        .on_hover_text("Esc — stops the save before it replaces the file")
                        .clicked()
                {
                    self.stop_save();
                }
                if let Some(text) = progress {
                    ui.label(text);
                    let size = ui.text_style_height(&egui::TextStyle::Body);
                    ui.add(egui::Spinner::new().size(size));
                    ui.separator();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(line).truncate());
                });
            });
        });
    }

    /// What is unsaved, in the info row's words: the pieces, stereo, the turn — or the crop
    /// alone.
    fn unsaved_words(&self) -> String {
        let pieces = self.timeline.clips().len();
        if self.unsaved() {
            format!(
                "unsaved: {pieces} piece{}{}{}",
                if pieces == 1 { "" } else { "s" },
                if self.timeline.stereo() {
                    ", stereo"
                } else {
                    ""
                },
                if self.timeline.turn() != 0 {
                    ", turned"
                } else {
                    ""
                }
            )
        } else {
            "unsaved: the crop".to_string()
        }
    }

    /// How it plays where that is not as the file is (17 §5, §6), for the info row and a
    /// terminal's status row: `audio 2/3` off the first pick, `speed 1.5×` off 1×, `muted`, or
    /// `volume 80 %` below 100 %.
    fn playing_words(&self) -> Vec<String> {
        let mut words = Vec::new();
        if let Some(track) = self
            .track
            .filter(|t| Some(*t) != self.media.probe.first_pick())
        {
            words.push(track_words(&self.media.probe.tracks, track, false));
        }
        if (self.speed - 1.0).abs() > 1e-9 {
            words.push(speed_words(self.speed));
        }
        let volume = self.volume.load(SeqCst);
        if self.muted {
            words.push("muted".to_string());
        } else if volume < 100 {
            words.push(format!("volume {volume} %"));
        }
        words
    }

    /// One line whatever it says (see [`super::one_line`]): the frame below must not move.
    fn info(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.monospace(self.about());
            // The zoom (08 §4a): device pixels per source pixel, and how it fits at the fit.
            if let Some(map) = self.map.filter(|_| !self.audio_only()) {
                ui.separator();
                let zoom = map.scale() * ui.ctx().pixels_per_point();
                ui.monospace(self.view.said(zoom));
            }
            // The loop, always said (`Shift+L`): a status line goes with the next play.
            ui.separator();
            ui.monospace(match self.looping {
                true => "loop on",
                false => "loop off",
            });
            // The speed and the sound where they are not as the file is (17 §5).
            for words in self.playing_words() {
                ui.separator();
                ui.monospace(words);
            }
            if let Some([x, y, w, h]) = self.crop() {
                ui.separator();
                let even = if w % 2 + h % 2 > 0 {
                    format!(" (exports {}×{})", w & !1, h & !1)
                } else {
                    String::new()
                };
                // Cut, not wrapped, on a narrow window: this line changes during a drag.
                let text = egui::RichText::new(format!("crop {x},{y} {w}×{h}{even}")).monospace();
                ui.add(egui::Label::new(text).truncate());
            }
            if self.has_edits() {
                ui.separator();
                let text = self.unsaved_words();
                ui.add(egui::Label::new(egui::RichText::new(text)).truncate());
                // 07 §3: whether the edits are on the local disk yet (the path whole on hover).
                let (kept, bad) = self.kept_line();
                if !kept.is_empty() {
                    ui.separator();
                    let color = if bad {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.add(egui::Label::new(egui::RichText::new(&kept).color(color)).truncate())
                        .on_hover_text(&kept);
                }
            }
            ui.separator();
            self.status.show(ui);
        });
    }

    fn picture(&mut self, ui: &mut egui::Ui) {
        let Some(src) = self.media.source_size() else {
            return;
        };
        self.rehome(ui.ctx());
        // The window's frame; the frame on black inside it — full screen, on black over all of
        // the room (08 §4a).
        let outer = ui.max_rect();
        let p = super::chrome::PALETTE;
        let panel = match self.full {
            true => outer,
            false => super::chrome::frame(&ui.painter_at(outer), outer, VIDEO_TITLE, true),
        };
        let painter = ui.painter_at(panel);
        painter.rect_filled(panel, 0.0, p.picture_back);
        if let Some(why) = &self.frame_failed {
            let width = (panel.width() - 16.0).max(super::chrome::CELL.x);
            let said = painter.layout(why.clone(), super::chrome::font(), p.error, width);
            let at = panel.center() - said.size() / 2.0;
            painter.galley(at, said, p.error);
            self.map = None;
            self.painted = true;
            return;
        }
        let Some(tex) = &self.tex else {
            painter.text(
                panel.center(),
                egui::Align2::CENTER_CENTER,
                "decoding…",
                super::chrome::font(),
                p.dim,
            );
            return;
        };
        // The picture's room: inside the frame with a margin, or the whole screen.
        let room = match self.full {
            true => panel,
            false => panel.shrink(4.0),
        };
        let shape = self.media.shape().unwrap_or(src);
        // Over the whole frame inside, as the image window's: a handle on the picture's edge is
        // painted half outside it, and a click reaches only the rect it falls in (F-click-slop).
        let resp = ui.allocate_rect(panel, Sense::click_and_drag());
        // The image's wheel, pinch, scroll and drags (08 §4a); full screen has no rectangle, so
        // a plain drag moves the picture there.
        let tex_id = tex.id();
        // A span shows the whole picture: no zoom or move there (17 §4).
        if !self.span {
            zoom::navigate(&mut self.view, ui, &resp, room, shape, self.full);
        }
        self.room = Some(room.size());
        // Spanning (17 §4): this display's slice of the frame laid over every display, the
        // frame the shell's viewports draw theirs of — each new frame in every slice.
        let spanned = (self.span)
            .then(|| super::display::spanned(ui.ctx(), tex_id, shape))
            .flatten();
        // Drawn at its shape, counted in source pixels: the rectangle lands on the source
        // pixels under any zoom.
        let map = match spanned {
            Some(disp) => Map { disp, src },
            None => self.view.map(room, shape, src),
        };
        painter.image(
            tex_id,
            map.disp,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        // The rectangle is an edit (07 §2): drawn only while editing is possible (§10).
        if self.editable() && !self.full {
            self.sel.handle(ui, &resp, map);
        }
        self.sel.draw(&painter, map);
        self.map = Some(map);
        self.painted = true;
    }

    /// Discard (07 §10): the edits go back to the file as it is and nothing more is written —
    /// this session's journal, the one it holds, removed as the window goes
    /// ([`MediaWindow::settle_journal`]); it closes without asking, unless an export runs.
    fn discard_edits(&mut self) {
        self.prompt = false;
        // With an export running the window still waits for it (closing again closes it now):
        // that rule is unchanged by the edits.
        self.close_ok = self.job.is_none();
        self.discard = true;
        self.timeline = Timeline::new(self.media.rate(), self.media.ticks());
        self.sel.clear();
        // The picture as the file shows it again, from the next pass ([`Self::sync_turn`]).
    }

    fn close_prompt(&mut self, ctx: &egui::Context) {
        // A file at a revision has nothing to ask about (its Discard removes the journal).
        if self.at_revision {
            self.prompt = false;
        }
        if !self.prompt {
            return;
        }
        let id = egui::Id::unique("unsaved-media");
        let can_save = self.can_replace
            && self.save_off.is_none()
            && self.left.is_none()
            && self.save_block().is_none()
            && !self.stale;
        let can_save_as = self.media.plan.is_some() && !self.stale;
        // A crop alone: Save and Save As write the edit list only (01 A4) — nothing to write.
        let crop_only = !self.unsaved() && !self.unknown;
        let (can_save, can_save_as) = if crop_only {
            (false, false)
        } else {
            (can_save, can_save_as)
        };
        let exporting = self.job.is_some();
        let discard_hover = match &self.journal_dir {
            Some(dir) => format!("deletes the kept edits at {}", super::binary::tilde(dir)),
            None => "the edits are not kept anywhere".to_string(),
        };
        let modal = super::chrome::dialog(ctx, id, "Unsaved changes", |ui| {
            ui.set_width(360.0);
            ui.label(if crop_only {
                format!(
                    "Discard the crop drawn on {}? Save writes the edit list only; Export crops.",
                    self.title
                )
            } else {
                format!("Save the changes to {} before closing?", self.title)
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if can_save
                    && ui
                        .add_enabled(!exporting, egui::Button::new("Save"))
                        .on_disabled_hover_text("an export is running")
                        .clicked()
                {
                    self.prompt = false;
                    self.start_save(ctx, true);
                }
                // The window closes only after a Save As that landed (07 §10).
                if can_save_as
                    && ui
                        .add_enabled(!exporting, egui::Button::new("Save As…"))
                        .on_disabled_hover_text("an export is running")
                        .clicked()
                {
                    self.prompt = false;
                    self.open_save_as(true);
                }
                if ui.button("Discard").on_hover_text(&discard_hover).clicked() {
                    self.discard_edits();
                    super::request_close(ctx);
                }
                if ui.button("Cancel").clicked() {
                    self.prompt = false;
                }
            });
        });
        if modal.should_close() {
            self.prompt = false;
        }
    }

    /// The decoders the window keeps for its file: the paused-frame scrubber (video) and the
    /// waveform (audio).
    /// A window that was a preview starts from what the preview made (02 §4.4): its frame is
    /// kept, not decoded again; its peaks stay, and the waveform's decode goes on from where
    /// they end.
    fn start_decoders(&mut self, ctx: &egui::Context) {
        // A preview's frame is one of the size it decoded at: kept only at that size.
        let at_preview_size = self.decode == self.media.decode_size();
        let kept = (self.first.take())
            .filter(|_| at_preview_size)
            .map(|rgba| (0, rgba));
        self.scrub = match self.decode {
            Some(size) => Scrubber::start_sized(&self.media, size, ctx.clone(), SCRUB_BUDGET, kept),
            None => None,
        };
        self.rewave = false;
        self.start_wave(ctx);
    }

    /// A sound's waveform — of its first pick (17 §5), as the preview's — from the peaks a
    /// preview (or the window, hidden) left, on from where they end, else from the start.
    fn start_wave(&mut self, ctx: &egui::Context) {
        if self.audio_only() {
            if !matches!(self.peaks, Some((_, None))) {
                self.began_on.wave = self.session();
            }
            let waker = ctx.clone();
            let wake = move || waker.request_repaint();
            let m = &self.media;
            let sound = (m.wave_track(), m.lanes().max(1));
            self.wave = Some(match self.peaks.take() {
                Some((peaks, None)) => wave::Decode::done(peaks),
                Some((peaks, Some(upto))) => {
                    wave::resume(&m.tools, &m.input, sound, m.duration, (peaks, upto), wake)
                }
                None => wave::start(&m.tools, &m.input, sound, m.duration, wake),
            });
        }
    }

    /// What the file is, in one line: the picture's size, rate and length, or the sound's
    /// channels and rate (its waveform's stream's, the first pick) and length.
    fn about(&self) -> String {
        let m = &self.media;
        match m.video {
            Some((w, h)) => format!(
                "{w}×{h}{}{} · {:.2} fps · {}{}",
                if m.probe.rotation == 0 {
                    String::new()
                } else {
                    format!(" (rotated {}°)", m.probe.rotation)
                },
                // The turn from the file (VW-orient), as the image window says it.
                match m.turn() {
                    0 => String::new(),
                    q => format!(" · {}°", u32::from(q) * 90),
                },
                m.fps,
                clock_text(m.duration),
                if m.has_audio {
                    " · audio"
                } else {
                    " · no audio"
                }
            ),
            None => format!(
                "audio · {}{} · {}",
                match m.wave_channels().0 {
                    1 => "mono".to_string(),
                    2 => "stereo".to_string(),
                    n => format!("{n} channels · first 2 shown"),
                },
                m.wave_rate()
                    .map(|r| format!(" · {r} Hz"))
                    .unwrap_or_default(),
                clock_text(m.duration)
            ),
        }
    }

    /// The window as a preview (02 §4.2): in a single-lined frame — the side does not have the
    /// keyboard — the frame its preparation decoded, fitted, or the waveform it read, and under
    /// it what the file is ([`MediaWindow::about`]; a waveform that covers only the sound's
    /// start says so). Nothing in it takes input, and it runs nothing.
    fn preview_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.rehome(&ctx);
        if self.tex.is_none() {
            if let Some(rgba) = self.first.clone() {
                self.show_frame(&ctx, &rgba, 0.0, Some(0));
            }
        }
        let p = super::chrome::PALETTE;
        let mut line = self.about();
        if let Some((_, Some(upto))) = &self.peaks {
            line.push_str(&format!(" · preview of the first {}", span_text(*upto)));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let outer = ui.max_rect();
                let title = if self.audio_only() {
                    AUDIO_TITLE
                } else {
                    VIDEO_TITLE
                };
                let inner = super::chrome::frame(&ui.painter_at(outer), outer, title, false);
                let painter = ui.painter_at(inner);
                let font = super::chrome::font();
                let width = inner.width().max(super::chrome::CELL.x);
                let said = painter.layout(line, font.clone(), p.text, width);
                let said_h = said.size().y.min(inner.height());
                let room = Rect::from_min_max(
                    inner.min,
                    Pos2::new(inner.right(), inner.bottom() - said_h),
                );
                painter.galley(Pos2::new(inner.left(), room.bottom()), said, p.text);
                if self.audio_only() {
                    let lanes = self.media.lanes().max(1);
                    let room = room.shrink(4.0);
                    painter.rect_filled(room, 0.0, p.timeline);
                    let columns = room.width().max(1.0) as usize;
                    if let Some(cols) = self.preview_columns(columns, lanes) {
                        paint_wave(&painter, room, &cols, self.media.lane_names(), &font);
                    }
                } else {
                    painter.rect_filled(room, 0.0, p.picture_back);
                    if let (Some(tex), Some(src)) = (&self.tex, self.media.source_size()) {
                        painter.image(
                            tex.id(),
                            super::fit(room.shrink(4.0), self.media.shape().unwrap_or(src)),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                }
            });
        self.painted = true;
    }

    /// A previewed sound's columns: the peaks its preparation read, over the whole width —
    /// when they cover only the sound's start, that start.
    fn preview_columns(&mut self, width: usize, lanes: usize) -> Option<Vec<Vec<[f32; 2]>>> {
        let (peaks, upto) = self.peaks.as_ref()?;
        let key = (0, peaks.version, width, lanes);
        if let Some((k, cols)) = &self.columns {
            if *k == key {
                return Some(cols.clone());
            }
        }
        let rate = self.media.rate();
        let secs = upto.unwrap_or(self.media.duration);
        let shown = Timeline::new(rate, ((secs * rate).round() as Tick).max(1));
        let cols = wave::columns(peaks, &shown, width, lanes);
        self.columns = Some((key, cols.clone()));
        Some(cols)
    }
}

impl Drop for MediaWindow {
    fn drop(&mut self) {
        // A Save As still writing is stopped, and waited for: only sopen's staging is removed.
        if let Some((modal, ..)) = self.save_as.take() {
            modal.cancel();
            drop(modal);
        }
        let saving = self.save.is_some();
        let left = match (self.job.take(), self.save.take()) {
            (Some(job), _) => Some(Leftover::Export(job)),
            (None, Some(save)) => Some(Leftover::Save(save)),
            _ => None,
        };
        if left.is_some() {
            *self.leftover.lock().unwrap() = left;
        }
        // Where it was left, for the next open (17 §5).
        self.keep_place();
        // Closing (07 §3): the edits are written once more and kept, or — nothing unsaved, or
        // Discard — the journal goes. A Save still running holds the journal and settles it.
        if !saving && !self.preview {
            self.settle_journal();
        }
    }
}

impl super::Window for MediaWindow {
    fn ui(&mut self, ui: &mut egui::Ui) {
        if self.preview {
            // Only what its preparation made: no decoder, no playback, no bars, no input.
            self.preview_ui(ui);
            return;
        }
        let ctx = ui.ctx().clone();
        // A video's view in a terminal is cells, its frame a region (X7-video).
        let cells = self.in_cells(&ctx);
        // On a remote screen nothing plays here (10 §8, T22): a playback the window started
        // before the switch back stops where it is.
        if on_a_remote_screen(&ctx) && self.player.is_some() {
            self.pause(&ctx);
        }
        // The picture as the edit list turns it, whatever changed the list (Discard, a hook's
        // state): before the decoders start, at that turn.
        self.sync_turn(&ctx);
        // In a terminal the decoders start once the pass has laid out the region they decode
        // for ([`MediaWindow::cells_screen`]).
        if !self.started && !cells {
            self.started = true;
            self.start_planning(&ctx);
            self.start_decoders(&ctx);
            self.seek(&ctx, self.marks.t);
        }
        if std::mem::take(&mut self.reseek) {
            // Shown again: the frame where playback stopped when it was hidden.
            self.seek(&ctx, self.marks.t);
        }
        if std::mem::take(&mut self.rewave) {
            // Shown again: the waveform's decode goes on from where it stopped.
            self.start_wave(&ctx);
        }
        self.start_recovery(&ctx);
        self.poll_recovery();
        // Where the file was left (17 §5), once what an earlier session left is listed.
        self.resume_once(&ctx);
        self.poll_restoring(&ctx);
        // Losing the keyboard focus writes the edits at once (07 §3), on a worker.
        let focused = ctx.input(|i| i.focused);
        if self.focused && !focused && self.save.is_none() {
            self.note_edits(Instant::now());
            self.write_soon = true;
        }
        self.focused = focused;
        self.poll_planning();
        if self.export_hold.is_some() && self.planning.is_none() && !self.hold_started {
            self.hold_started = true;
            self.start_export(&ctx);
        }
        if std::mem::take(&mut self.ask_close) {
            // `SOPEN_STATE` `close=ask`: as if closing were asked for (the prompt's receipt).
            super::Window::close_requested(self);
        }
        self.poll_export(&ctx);
        self.poll_save(&ctx);
        // (Nothing to act on before the decoders start.)
        if self.started {
            self.keys(&ctx);
            self.clipboard(&ctx);
        }
        // A display a move went to is named for a while (17 §4).
        super::display::expire(&ctx, &mut self.status);
        // The run's volume, which another window may have changed (17 §5).
        self.sync_gain();
        self.pump(&ctx);
        self.reading(&ctx);
        // A sound's first peaks are its first content on screen.
        if !self.marked && self.audio_only() {
            let peaks = self.wave.as_ref().and_then(|w| {
                w.peaks
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|p| p.read > 0.0 || p.complete)
            });
            if peaks == Some(true) {
                self.first_shown();
            }
        }
        if self.player.is_none() {
            let mut reply = self.scrub.as_ref().map(|s| s.result.lock().unwrap());
            let scrubbed = reply.as_mut().and_then(|r| r.take());
            if let (Some(Err(_)), Some(reply)) = (&scrubbed, &reply) {
                self.began_on.frame = reply.began;
            }
            drop(reply);
            match scrubbed {
                Some(Ok(frame)) => {
                    let rgba = frame.rgba.clone();
                    self.show_frame(&ctx, &rgba, frame.t, Some(frame.key));
                }
                // The host is gone, not the frame: what is on screen stays, the row says why, and
                // it is asked for again once the stream is back ([`MediaWindow::go_on`]).
                Some(Err(e)) if self.cut_off(self.began_on.frame) => {
                    self.asked = None;
                    self.lost = Some(e.clone());
                    self.status = Status::error(e);
                }
                // No frame, and none was ever on screen: the file cannot be shown after all.
                // The window does not sit there for ever: the open has failed — it says why
                // and asks to be closed (its opener says it: back in the list, or the error
                // `sopen` ends with).
                // Only a window still as it was opened: once its owner has edited (or the edit
                // was undone: the history is theirs), or a Save or an Export runs, it stays —
                // the failure is said below and closing is handled as ever.
                Some(Err(e)) if self.tex.is_none() && self.failed.is_none() && self.as_opened() => {
                    let why = format!("cannot show {}: {e}", self.title);
                    self.outcome.lock().unwrap().failed = Some(why.clone());
                    self.failed = Some(why);
                    self.asked = None;
                    self.status = Status::error(e);
                    super::request_close(&ctx);
                }
                // What was asked for is not coming: what is said is why, not the read. The
                // picture of another place goes, so as not to stand for this one: the failure
                // is said where it was.
                Some(Err(e)) => {
                    self.asked = None;
                    self.tex_at = None;
                    self.frame_failed = Some(e.clone());
                    self.status = Status::error(e);
                }
                None => {}
            }
        }
        self.go_on(&ctx);
        // A report that lands while the button is down (a drag, or a press that may become one)
        // waits until it is let go: its row would move the frame under the pointer.
        let held = self.sel.dragging() || ctx.input(|i| i.pointer.primary_down());
        if !held {
            if let Some(next) = self.pending_notices.take() {
                self.notices = next;
            }
        }
        // A row that asks something came up (an interrupted Save's file, an earlier session's
        // journal): full screen gives way to it, as `F` does not go full screen over one. (A
        // video's is a terminal's too, X7-video.)
        if self.full && !self.rows_free_of_questions() {
            self.full = false;
        }
        // The span goes with full screen, in a terminal, and where one display is left of the
        // list (17 §4).
        if self.span && !super::display::span_holds(&ctx) {
            self.status = Status::info(super::display::ONE_DISPLAY);
            self.span = false;
        }
        self.span &= self.full && !self.audio_only() && !cells;
        // Full screen (08 §4a): asked for again in every pass that keeps it — over every display
        // while it spans (17 §4).
        let full = self.full && !self.audio_only();
        if full {
            super::full_screen(&ctx, super::Display::spanning(self.span));
            if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_pressed()) {
                self.pointer_moved = Some(Instant::now());
            }
        }
        if cells {
            // A video's view in a terminal: its screen in cells (X7-video).
            self.cells_screen(ui, &ctx, full);
            self.follow_decode_cells(&ctx);
            self.tick_journal(&ctx);
            self.save_as_receipt(&ctx);
            self.close_prompt(&ctx);
            self.show_save_as(&ctx);
            return;
        }
        if full {
            // One status row: the info row, at the bottom.
            egui::Panel::bottom("info-full").show(ui, |ui| {
                ui.add_space(2.0);
                self.info(ui);
                ui.add_space(2.0);
            });
        } else {
            egui::Panel::top("info").show(ui, |ui| {
                ui.add_space(3.0);
                self.info(ui);
                ui.add_space(1.0);
            });
        }
        let warn = ui.visuals().warn_fg_color;
        let error = ui.visuals().error_fg_color;
        let lines: Vec<(String, Color32)> = (!self.media.notes.is_empty())
            .then(|| {
                (
                    format!("Save / Export: {}", self.media.notes.join("; ")),
                    warn,
                )
            })
            .into_iter()
            .chain(
                self.opened
                    .iter()
                    .chain(&self.notices)
                    .map(|n| (n.clone(), error)),
            )
            .collect();
        // Full screen: the rows that must be read whole wait for its end.
        if !lines.is_empty() && !full {
            egui::Panel::top("disclosures").show(ui, |ui| {
                super::disclosures(ui, &lines);
                ui.add_space(2.0);
            });
        }
        // What an earlier session left, and a cut-off Save's question (07 §3, §3.1).
        if !self.rows.is_empty() || self.left.is_some() {
            egui::Panel::top("recovery").show(ui, |ui| {
                self.recovery_ui(ui);
                ui.add_space(2.0);
            });
        }
        let mut seek = None;
        let audio_only = self.audio_only();
        // The F-key row, the window's last (on its own: the browser around it has the row);
        // full screen hides it, and its F1 and F3 still act.
        let video = !audio_only;
        super::own_keys_with(
            ui,
            super::chrome::MEDIA_KEYS,
            || key_lines(video, true),
            !full,
        );
        // Full screen: the transport while the pointer moves, and for TRANSPORT_SHOWN after;
        // while the pointer is on it, it stays.
        let on_it = ctx
            .input(|i| i.pointer.hover_pos())
            .zip(self.transport_rect)
            .is_some_and(|(p, r)| r.contains(p));
        let moved = self.pointer_moved.map(|at| at.elapsed());
        let transport = !full || on_it || moved.is_some_and(|d| d < TRANSPORT_SHOWN);
        if let (true, Some(d)) = (full && !on_it, moved.filter(|d| *d < TRANSPORT_SHOWN)) {
            ctx.request_repaint_after(TRANSPORT_SHOWN - d);
        }
        // Beside the picture as a bottom row; full screen, over it (below), so showing it never
        // changes the picture's room — nor its decode size.
        if transport && !full {
            let shown = egui::Panel::bottom("transport").show(ui, |ui| {
                ui.add_space(4.0);
                if !audio_only {
                    seek = self.timeline(ui, 34.0, false);
                    ui.add_space(4.0);
                }
                self.transport(ui);
                ui.add_space(4.0);
            });
            self.transport_rect = Some(shown.response.rect);
        } else if !transport {
            self.transport_rect = None;
        }
        let central = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if audio_only {
                    // The window's frame, the waveform's timeline inside it.
                    let outer = ui.max_rect();
                    let inner =
                        super::chrome::frame(&ui.painter_at(outer), outer, AUDIO_TITLE, true);
                    let room = inner.shrink(4.0);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                        let h = ui.available_height().max(60.0);
                        seek = self.timeline(ui, h, true).or(seek);
                    });
                    let loading = self.loading;
                    self.painted = self.wave.as_ref().is_some_and(|w| {
                        w.peaks.lock().unwrap().as_ref().is_some_and(|p| {
                            p.complete || p.error.is_some() || (loading && p.read > 0.0)
                        })
                    });
                } else {
                    self.picture(ui);
                }
            });
        if transport && full {
            // Over the picture's foot, in a layer above it, as wide as the screen.
            let room = central.response.rect;
            let shown = egui::Area::new(egui::Id::unique("sopen-transport-over"))
                // Above the picture (a panel's layer), under every dialog (the close prompt,
                // Save As, F1's help): they keep their clicks.
                .order(egui::Order::Middle)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(room.left_bottom())
                .show(&ctx, |ui| {
                    egui::Frame::NONE
                        .fill(ui.visuals().panel_fill)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_width(room.width() - 16.0);
                            seek = self.timeline(ui, 34.0, false);
                            ui.add_space(4.0);
                            self.transport(ui);
                        });
                });
            self.transport_rect = Some(shown.response.rect);
        }
        if let Some((t, done)) = seek {
            self.scrub_to(&ctx, t, done);
        }
        self.follow_decode(&ctx);
        self.tick_journal(&ctx);
        self.save_as_receipt(&ctx);
        self.close_prompt(&ctx);
        self.show_save_as(&ctx);
    }

    fn failure(&self) -> Option<String> {
        self.failed.clone()
    }

    fn ready(&self) -> bool {
        if self.preview {
            return self.painted;
        }
        if self.failed.is_some() {
            return true;
        }
        let frame_ok = self.audio_only() || self.frame_ready() || self.lost.is_some();
        // With the export hook, the shot is taken while the export is held mid-way.
        let export_ok = self.export_hold.is_none()
            || self
                .job
                .as_ref()
                .is_some_and(|j| j.progress.load(SeqCst) >= 300);
        let planned = self.planning.is_none() && !self.unplanned;
        // Under `SOPEN_SAVE_AS` (a receipt), once that Save As holds or has ended.
        let save_as = match &self.save_as {
            Some((modal, ..)) => !modal.busy() || self.save_as_held.load(SeqCst),
            None => self.save_as_hook.is_none(),
        };
        // And once what an earlier session left is listed (its rows on screen).
        let listed = self.at_revision || (self.recovery_started && self.recovering.is_none());
        self.painted
            && frame_ok
            && self.player.is_none()
            && export_ok
            && self.save.is_none()
            && planned
            && save_as
            && listed
    }

    fn keys(&self) -> &'static [super::chrome::FKey] {
        super::chrome::MEDIA_KEYS
    }

    fn follow(&mut self, link: &crate::remote::link::Watch) {
        if let Some(stream) = self.stream() {
            self.linked = true;
            stream.follow(link);
        }
    }

    /// Hidden as a view of the browser's viewer, nothing plays (08 §5, D1): playback stops at
    /// its place, which is kept, as In/Out and the selection are.
    ///
    /// Hidden, it reads nothing either: its stream does not poll (06 §5, as the hex, text and
    /// image windows' do not), and the waveform's decode stops, its peaks so far parked with
    /// how far they reach; shown again, the decode goes on from there, as after a preview's
    /// hand-over (02 §4.4).
    fn set_shown(&mut self, shown: bool) {
        if let Some(stream) = self.stream() {
            stream.set_visible(shown);
        }
        if shown {
            return;
        }
        self.replay = None;
        if self.audio_only() {
            // As a pause (`pause`): a stopped sound waits for nothing new at its place.
            self.unasked();
        }
        if let Some(player) = self.player.take() {
            self.marks.t = self.clock_of(&player);
            self.reseek = true;
        }
        // (A preview's peaks are its preparation's, decoded nowhere: they stay.)
        if let Some(decode) = self.wave.take_if(|_| !self.preview) {
            let peaks = decode
                .peaks
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            // Dropped, the decode's ffmpeg is stopped.
            drop(decode);
            self.peaks = peaks.map(|p| {
                let upto = (!p.complete && p.error.is_none()).then_some(p.read);
                (p, upto)
            });
            self.rewave = true;
        }
    }

    /// Its close prompt or Save As is the view keys' Question (08 §4); full screen keeps its Esc
    /// (08 §4a).
    fn view_state(&mut self) -> crate::view_keys::State {
        if self.prompt || self.save_as.is_some() {
            crate::view_keys::State::Question
        } else if self.full {
            crate::view_keys::State::FullScreen
        } else {
            crate::view_keys::State::Free
        }
    }

    fn full_screen(&self) -> bool {
        self.full && !self.preview
    }

    fn key_lines(&self) -> Vec<(String, String)> {
        key_lines(!self.audio_only(), false)
    }

    fn take_step(&mut self) -> Option<i8> {
        self.step.take()
    }

    fn steps_media(&self) -> bool {
        true
    }

    /// What the folder's next video or sound keeps (17 §5): a video's full screen and contain /
    /// fill (08 §4a's step), the speed and the mute — the volume is the run's anyway.
    fn kept(&self) -> super::Kept {
        super::Kept {
            full: self.full && !self.audio_only(),
            fill: self.view.fill,
            played: Some(super::Played {
                speed: self.speed,
                muted: self.muted,
            }),
        }
    }

    /// Told before the first pass: a sound has no full screen to keep.
    fn keep(&mut self, kept: super::Kept) {
        if !self.audio_only() {
            self.full = kept.full;
            self.view = zoom::View {
                fill: kept.fill,
                ..zoom::View::default()
            };
        }
        if let Some(played) = kept.played {
            self.speed = playback::speed_within(played.speed);
            self.muted = played.muted;
        }
    }

    /// Why a step went nowhere (17 §5, 08 §4a's rules), on its own status row.
    fn tell(&mut self, line: Status) {
        self.status = line;
    }

    /// In a terminal a video's view is cells, its frame a region (X7-video); a sound's window,
    /// a preview and the window are egui's.
    fn paints_cells_in(&self, ctx: &egui::Context) -> bool {
        self.in_cells(ctx)
    }

    fn saves_landed(&self) -> u64 {
        self.saves_landed
    }

    fn journal_end(&self) -> Option<super::JournalEnd> {
        Some(self.journal_end.clone())
    }

    /// What a switch of views asks or waits for (08 §5): a Save, an Export or a Save As
    /// running is waited for as a Save is (it writes through the views' save session).
    fn discard(&mut self) {
        self.discard_edits();
    }

    fn hold(&mut self) -> crate::views::Hold {
        if self.busy() {
            crate::views::Hold::Saving
        } else if self.unsaved() {
            crate::views::Hold::Unsaved
        } else {
            crate::views::Hold::Clean
        }
    }

    /// A preview (02 §4.2) shows what its preparation made, without bars, takes no input and
    /// never plays; `false` is the hand-over (02 §4.4): the media window from here on — its
    /// decoders start from the preview's frame and peaks, and the file as opened is hashed for
    /// Save (left undone while it was only looked at). How Save and Export render it came with
    /// the preview.
    fn set_preview(&mut self, on: bool) {
        if on {
            self.player = None;
        } else if self.preview {
            self.columns = None;
            self.painted = false;
            if let Some(cache) = self.cache_root.take() {
                sweep(&cache);
            }
            self.file.lock().unwrap().hash_in_background();
        }
        self.preview = on;
    }

    /// A file at a revision (03 §6.3): it plays and selects, but nothing is edited; Save, Save
    /// As and Export are off with [`AT_A_REVISION`] on hover and refused with it; no journal is
    /// kept or looked for.
    fn set_read_only(&mut self, read_only: bool) {
        self.at_revision = read_only;
        if read_only {
            // Told late (its opener says so before the first pass): an earlier session's rows
            // go unanswered — their Restore, Discard and Remove all write — and so do the
            // close prompt, the question about an interrupted save's file, a generation still
            // to be written and a Save As not writing yet. A save, an export or a generation
            // already writing finishes.
            self.rows.clear();
            self.recovering = None;
            self.prompt = false;
            self.write_soon = false;
            if self.answering.is_none() {
                self.left = None;
            }
            if self
                .save_as
                .as_ref()
                .is_some_and(|(modal, ..)| !modal.busy())
            {
                self.save_as = None;
            }
        }
    }

    fn close_requested(&mut self) -> bool {
        // A preview holds nothing unsaved and writes nothing: dropping it asks nothing.
        if self.preview {
            return true;
        }
        // Nor does a file at a revision: nothing of it can be saved anywhere.
        if self.at_revision && self.save.is_none() && self.save_as.is_none() && self.job.is_none() {
            return true;
        }
        if self.close_ok {
            return self.go();
        }
        // Nor does one that failed to show its file, still as it was opened: it goes. (One
        // edited or writing since then is asked as any other, and its open did not fail.)
        if self.failed.is_some() {
            if self.as_opened() {
                return self.go();
            }
            self.failed = None;
            self.outcome.lock().unwrap().failed = None;
        }
        if let Some((modal, ..)) = &self.save_as {
            // A Save As under way is stopped, and the modal says so; the window asks again.
            if modal.busy() {
                modal.cancel();
                return false;
            }
        }
        if self.save.is_some() {
            // Never close mid-write: the window closes once the save has reported. Said in the
            // rows (read whole on a narrow window), after any report still held.
            self.close_when_saved = true;
            self.status = Status::info("saving…");
            let mut next = self
                .pending_notices
                .take()
                .unwrap_or_else(|| self.notices.clone());
            if !next.iter().any(|n| n == CLOSES_AFTER_SAVE) {
                next.push(CLOSES_AFTER_SAVE.to_string());
            }
            self.pending_notices = Some(next);
            return false;
        }
        if self.unsaved_nowhere() && !self.stale {
            // Closing writes the newest edits at once (07 §3), on a worker, while the prompt
            // asks; whatever the answer, the window goes only once they are on disk.
            self.note_edits(Instant::now());
            if self.keeping_before_close() && self.writing.is_none() {
                self.write_soon = true;
            }
            self.prompt = true;
            return false;
        }
        if self.job.is_none() {
            return self.go();
        }
        if self.close_when_done {
            // Second request: the window goes now; `open` waits for the export and prints
            // its outcome in the terminal.
            return self.go();
        }
        self.close_when_done = true;
        self.status = Status::info("exporting…");
        // What a second close does goes to the rows (read whole), after any report still held.
        let mut next = self
            .pending_notices
            .take()
            .unwrap_or_else(|| self.notices.clone());
        next.push(CLOSE_AGAIN.to_string());
        self.pending_notices = Some(next);
        false
    }
}

/// A media window as `open` makes it, for other modules' tests (the terminal's, X7-video): its
/// sound to `sink`, and what they read of it.
#[cfg(test)]
pub(crate) struct TestWindow(MediaWindow);

/// A frame's timeline time and its source frame, when known ([`TestWindow::shown`]).
#[cfg(test)]
pub(crate) type FrameAt = (f64, Option<Tick>);

#[cfg(test)]
impl TestWindow {
    /// The window on the local file `path`, its cache and work folders under `dir`.
    pub(crate) fn open(path: &Path, dir: &Path, sink: Sink) -> TestWindow {
        use crate::remote::RemoteFs as _;
        let media = Media::probe(path).unwrap();
        let abs = path.to_str().unwrap().to_string();
        let mut fs = crate::remote::LocalFs::new();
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
        // A volume of its own: tests run at once in one process.
        win.volume = Box::leak(Box::new(AtomicU32::new(100)));
        TestWindow(win)
    }

    /// The window's speed, the run's volume (percent) and whether it is muted.
    pub(crate) fn sound(&self) -> (f64, u32, bool) {
        (self.0.speed, self.0.volume.load(SeqCst), self.0.muted)
    }

    /// The audio stream it plays (17 §5's `#`), its index among the audio streams.
    pub(crate) fn track(&self) -> Option<usize> {
        self.0.track
    }

    /// The playback's speed and the gain its output applies now (none without sound).
    pub(crate) fn playing(&self) -> Option<(f64, Option<f32>)> {
        (self.0.player.as_ref()).map(|p| (p.speed(), p.gain()))
    }

    /// The timeline's length (seconds) and the time of its last frame.
    pub(crate) fn ends(&self) -> (f64, f64) {
        let tl = &self.0.timeline;
        (self.0.length(), tl.secs(tl.len() - 1))
    }

    /// How often playback was started (the audio output is opened there).
    pub(crate) fn plays(&self) -> usize {
        self.0.plays
    }

    /// Playback runs: its frames shown and dropped so far.
    pub(crate) fn player(&self) -> Option<(u64, u64)> {
        self.0.player.as_ref().map(Player::stats)
    }

    /// The playhead (timeline seconds).
    pub(crate) fn playhead(&self) -> f64 {
        self.0.marks.t
    }

    /// The size frames are decoded at.
    pub(crate) fn decode(&self) -> Option<(u32, u32)> {
        self.0.decode
    }

    /// The frame on screen: its time and source frame, and its pixels as they were put up.
    pub(crate) fn shown(&self) -> Option<(FrameAt, &[u8])> {
        Some((self.0.tex_at?, &self.0.shown_rgba))
    }

    /// The status text and whether it is an error.
    pub(crate) fn status(&self) -> (String, bool) {
        (self.0.status.text.clone(), self.0.status.error)
    }

    /// The status row emptied, so the next line said is a key's own.
    pub(crate) fn clear_status(&mut self) {
        self.0.status = Status::default();
    }

    /// Where the window's own (egui) pass drew the frame: none in a terminal.
    pub(crate) fn mapped(&self) -> bool {
        self.0.map.is_some()
    }

    /// The frame asked for is on screen.
    pub(crate) fn frame_ready(&self) -> bool {
        self.0.frame_ready()
    }

    /// Its file's place kept in `dir` (17 §5's resume), told before its first pass.
    pub(crate) fn resume_in(&mut self, dir: &Path) {
        self.0.resume_dir = Some(dir.to_path_buf());
    }

    /// Whether it has looked for its file's place (17 §5).
    pub(crate) fn looked(&self) -> bool {
        self.0.opened_at.is_some()
    }

    /// The playhead at `t` and the selection `in_s`–`out_s` (timeline seconds), as I and O leave
    /// them.
    pub(crate) fn select(&mut self, t: f64, in_s: f64, out_s: f64) {
        self.0.marks = Marks {
            t,
            in_s: Some(in_s),
            out_s: Some(out_s),
        };
    }

    /// Where the playback running now started, and whether it loops the selection (17 §5).
    pub(crate) fn played_from(&self) -> (f64, bool) {
        (self.0.played_from, self.0.looped)
    }
}

#[cfg(test)]
impl super::Window for TestWindow {
    fn ui(&mut self, ui: &mut egui::Ui) {
        super::Window::ui(&mut self.0, ui);
    }

    fn ready(&self) -> bool {
        super::Window::ready(&self.0)
    }

    fn close_requested(&mut self) -> bool {
        super::Window::close_requested(&mut self.0)
    }

    fn keys(&self) -> &'static [super::chrome::FKey] {
        super::Window::keys(&self.0)
    }

    fn view_state(&mut self) -> crate::view_keys::State {
        super::Window::view_state(&mut self.0)
    }

    fn full_screen(&self) -> bool {
        super::Window::full_screen(&self.0)
    }

    fn key_lines(&self) -> Vec<(String, String)> {
        super::Window::key_lines(&self.0)
    }

    fn paints_cells_in(&self, ctx: &egui::Context) -> bool {
        super::Window::paints_cells_in(&self.0, ctx)
    }

    fn take_step(&mut self) -> Option<i8> {
        super::Window::take_step(&mut self.0)
    }
}

mod file;

mod child;
#[cfg(test)]
pub(crate) mod fixtures;
pub mod mp3;
pub mod preview;
pub mod resume;
pub mod timeline;
pub mod wave;

#[cfg(test)]
mod edit_tests;

#[cfg(test)]
mod save_tests;

#[cfg(test)]
mod live_tests;

#[cfg(test)]
mod input_tests;

#[cfg(test)]
mod preview_tests;

#[cfg(test)]
mod stream_tests;

#[cfg(test)]
mod link_tests;

#[cfg(test)]
mod turn_tests;

#[cfg(test)]
mod transport_tests;

#[cfg(test)]
mod loop_list_tests;

#[cfg(test)]
mod tracks_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::{LocalFs, RemoteFs};

    /// Closing during an export: the first request keeps the window (it closes when the export
    /// reports), the second closes it, and the in-flight export is handed to `open`, which
    /// waits and prints its outcome — never an exit with the write unreported.
    #[test]
    fn close_during_export_hands_the_job_over() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("v.mp4");
        std::fs::write(&path, b"x").unwrap();
        let abs = path.to_str().unwrap().to_string();
        let mut fs = LocalFs::new();
        let at = fs.stat(&abs).unwrap();
        let origin = Origin::new(Box::new(fs), None, None, abs, at);
        let media = test_media(path, Some((64, 36)), 4.0);
        let leftover: Arc<Mutex<Option<Leftover>>> = Arc::default();
        let (tx, rx) = mpsc::channel();
        let file = MediaFile::new(origin, &tmp.path().join("cache"));
        let mut w = MediaWindow::new(
            media,
            file,
            tmp.path().join("work"),
            Marks::default(),
            Selection::default(),
            Vec::new(),
        );
        w.sink = Sink::Null;
        w.leftover = leftover.clone();
        w.job = Some(ExportJob {
            progress: Arc::default(),
            rx,
            stop: Arc::default(),
        });
        use super::super::Window;
        assert!(!w.close_requested(), "first close waits for the export");
        assert_eq!(w.pending_notices, Some(vec![CLOSE_AGAIN.to_string()]));
        assert!(w.close_requested(), "second close closes the window");
        drop(w);
        let Some(Leftover::Export(job)) = leftover.lock().unwrap().take() else {
            panic!("export handed over");
        };
        tx.send(Ok(("box:/v.cut-1-2.mp4".to_string(), Vec::new())))
            .unwrap();
        let mut outcome = Outcome::default();
        let (status, _) = report_export(job.rx.recv().unwrap(), &mut outcome);
        assert!(outcome.exported);
        assert!(status.text.contains("exported box:/v.cut-1-2.mp4"));
    }

    /// A media file as the probe would describe it, without running ffprobe.
    pub(super) fn test_media(local: PathBuf, video: Option<(u32, u32)>, duration: f64) -> Media {
        Media {
            tools: Tools {
                ffmpeg: "ffmpeg".into(),
                ffprobe: "ffprobe".into(),
            },
            input: Input::path(&local),
            duration,
            video,
            rotation: 0,
            fps: 25.0,
            has_audio: false,
            channels: 0,
            sample_rate: None,
            notes: Vec::new(),
            probe: ffmpeg::parse_probe(r#"{"streams":[]}"#).unwrap(),
            plan: None,
            name: "v.mp4".to_string(),
            turn: 0,
        }
    }

    #[test]
    fn transport_text_keeps_its_width_wherever_the_playhead_is() {
        let duration = 754.0;
        let width = |t: f64, in_s: Option<f64>, out_s: Option<f64>| {
            let marks = Marks { t, in_s, out_s };
            transport_text(&marks, duration).chars().count()
        };
        let full = width(0.0, None, None);
        assert_eq!(
            transport_text(&Marks::default(), duration),
            " 0:00.00 / 12:34.00  ·  In  0:00.00  Out 12:34.00  (754.00 s)"
        );
        for (t, i, o) in [
            (599.99, None, None),
            (600.0, Some(1.0), Some(2.5)),
            (754.0, Some(600.0), None),
        ] {
            assert_eq!(width(t, i, o), full, "t={t} in={i:?} out={o:?}");
        }
    }

    #[test]
    fn clock_text_shapes() {
        assert_eq!(clock_text(0.0), "0:00.00");
        assert_eq!(clock_text(3.5), "0:03.50");
        assert_eq!(clock_text(62.257), "1:02.26");
        assert_eq!(clock_text(3723.0), "1:02:03.00");
        assert_eq!(clock_text(-1.0), "0:00.00");
    }

    #[test]
    fn marks_default_to_the_whole_file() {
        let mut m = Marks::default();
        assert_eq!(m.range(9.0), (0.0, 9.0));
        m.in_s = Some(2.0);
        assert_eq!(m.range(9.0), (2.0, 9.0));
    }

    fn tools_or_skip() -> Option<Tools> {
        match ffmpeg::resolve() {
            Ok(t) => Some(t),
            Err(e) if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
                panic!("SOPEN_REQUIRE_FFMPEG is set but {e}")
            }
            Err(e) => {
                eprintln!("skipping media export test: {e}");
                None
            }
        }
    }

    /// A phone video stored 640×360 with a 90° display matrix: the window works in the
    /// displayed 360×640 — the preview frames come out upright at that size and a crop drawn in
    /// those pixels exports as drawn. Skips where this ffmpeg cannot tag a rotation.
    #[test]
    fn rotated_video_previews_and_crops_in_display_pixels() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let plain = tmp.path().join("plain.mp4");
        let ok = std::process::Command::new(&tools.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
            .args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=25:duration=2",
            ])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&plain)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let src = tmp.path().join("phone.mp4");
        // ffprobe decides whether the fixture is rotated; the app's probe must then agree.
        if !crate::ffmpeg::fixtures::rotated_copy(&tools, &plain, &src) {
            return; // this ffmpeg cannot tag a fixture as rotated (said by `rotated_copy`)
        }
        assert_eq!(Media::probe(&src).unwrap().rotation % 180, 90);
        let media = Media::probe(&src).unwrap();
        assert_eq!(media.video, Some((360, 640)), "display size");
        let src_spec = playback::Source::whole(
            src.clone(),
            media.duration,
            media.decode_size().map(|size| (size, media.fps)),
            None,
        );
        assert_eq!(media.decode_size(), Some((360, 640)));
        let mut player =
            Player::start(&tools, &src_spec, 0.0, 0.0, Sink::Null, Arc::new(|| {})).unwrap();
        let begin = Instant::now();
        let frame = loop {
            if let Some(f) = player.pump(Instant::now()).frame {
                break f;
            }
            assert!(begin.elapsed().as_secs() < 10, "no frame");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(frame.rgba.len(), 360 * 640 * 4, "upright frame");
        let abs = src.to_str().unwrap().to_string();
        let mut fs = LocalFs::new();
        let at = fs.stat(&abs).unwrap();
        let mut origin = Origin::new(Box::new(fs), None, None, abs, at);
        let marks = Marks {
            t: 0.0,
            in_s: Some(0.5),
            out_s: Some(1.5),
        };
        let timeline = Timeline::new(media.rate(), media.ticks());
        let job = ExportWork::new(&media, &timeline, &marks, Some([10, 20, 300, 600]));
        let out = job
            .run(
                &mut origin,
                &media,
                &tmp.path().join("work"),
                &mut |_| {},
                &cut::Stop::default(),
            )
            .unwrap()
            .0;
        let probe = ffmpeg::probe(&tools, Path::new(&out)).unwrap();
        assert_eq!(probe.display, Some((300, 600)));
    }

    /// The window's export path (crop + cut) end to end on a local file: odd crop rounded to
    /// even, duration = Out − In (frame-exact), audio kept, original untouched, the result a new
    /// sibling.
    #[test]
    fn export_crops_and_cuts_into_a_sibling() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("clip.mp4");
        let ok = std::process::Command::new(&tools.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
            .args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=30:duration=4",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=4"])
            .args([
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&src)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let before = std::fs::read(&src).unwrap();
        let media = Media::probe(&src).unwrap();
        assert_eq!(media.video, Some((640, 360)));
        let abs = src.to_str().unwrap().to_string();
        let mut fs = LocalFs::new();
        let at = fs.stat(&abs).unwrap();
        let mut origin = Origin::new(Box::new(fs), None, None, abs, at);
        let marks = Marks {
            t: 1.0,
            in_s: Some(0.5),
            out_s: Some(2.25),
        };
        let timeline = Timeline::new(media.rate(), media.ticks());
        let job = ExportWork::new(&media, &timeline, &marks, Some([101, 51, 401, 201]));
        let mut last = 0.0;
        let path = job
            .run(
                &mut origin,
                &media,
                &tmp.path().join("work"),
                &mut |f| last = f,
                &cut::Stop::default(),
            )
            .unwrap()
            .0;
        // Cuts are at frame times: Out 2.25 s at 30 fps is the start of frame 68 (2.267 s) —
        // the frames before 2.25 s are all in, as `-to 2.25` had them.
        assert!(path.ends_with("/clip.cut-0.5-2.267.mp4"), "{path}");
        assert_eq!(last, 1.0);
        let probe = ffmpeg::probe(&tools, Path::new(&path)).unwrap();
        assert_eq!(probe.video, Some((400, 200)));
        assert!(probe.has_audio);
        let d = probe.duration.unwrap();
        assert!((d - 1.75).abs() <= 0.1, "duration {d}");
        // Frames 15..68, exactly.
        let frames = crate::cut::edit_tests::count_frames(&tools, Path::new(&path));
        assert_eq!(frames, 53, "frames");
        assert_eq!(std::fs::read(&src).unwrap(), before);
        // In after Out is refused before anything runs.
        let bad = Marks {
            t: 0.0,
            in_s: Some(3.0),
            out_s: Some(1.0),
        };
        let err = ExportWork::new(&media, &timeline, &bad, None)
            .run(
                &mut origin,
                &media,
                &tmp.path().join("work"),
                &mut |_| {},
                &cut::Stop::default(),
            )
            .unwrap_err();
        assert!(err.to_string().contains("must be after"), "{err}");
    }
}
