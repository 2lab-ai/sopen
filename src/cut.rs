//! `sopen cut` (spec §7): export `[in, out]` of a fetched media file (optionally cropped) and
//! publish it next to the original as `<stem>.cut-<in>-<out>.<ext>` — never over an existing file.
//! The same function serves remote targets (fetched copy → SFTP) and local ones (LocalFs).

use crate::ffmpeg::{self, EditSpec, Encode, ExportPlan, Input, MediaKind, Probe, Rect, Tools};
use crate::kind::{self, Kind};
use crate::remote::{random_hex, RemoteFs};
use anyhow::{bail, Result};
use std::path::Path;

#[derive(Debug, Clone, Copy)]
pub struct CutRequest {
    pub in_s: f64,
    pub out_s: f64,
    pub crop: Option<Rect>,
}

/// The kind `sopen cut` accepts, by extension, before anything is fetched (`.ts` counts as
/// video; ffprobe decides after the fetch).
pub fn media_kind_of(name: &str) -> Result<Kind> {
    match kind::by_extension(name) {
        Some(k @ (Kind::Video | Kind::Audio)) => Ok(k),
        None if kind::maybe_video(name) => Ok(Kind::Video),
        _ => bail!("cut works on audio and video files; {name} is neither"),
    }
}

/// Splits `name` into stem and extension (`a.b.mp3` → `a.b`, `mp3`).
pub(crate) fn stem_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

/// What an export of `src_name` (probed as `probe`) is: video or audio, the output extension,
/// and the plan — stream mapping, pixel format and what it will not keep. The window shows
/// the plan's notes before Export; the result line repeats them.
pub fn plan(
    tools: &Tools,
    probe: &Probe,
    src_name: &str,
) -> Result<(MediaKind, String, ExportPlan)> {
    // Only a source above 8 bits needs to know whether libx264 here does 10-bit.
    let x264 = if plan_asks_encoder(probe, src_name) {
        ffmpeg::encoder_pix_fmts(tools, PLAN_ENCODER).ok()
    } else {
        None
    };
    plan_with(probe, src_name, x264.as_ref())
}

/// The encoder [`plan`] asks ffmpeg about ([`plan_asks_encoder`]).
pub const PLAN_ENCODER: &str = "libx264";

/// The kind an export of `src_name` (probed as `probe`) is.
fn export_kind(probe: &Probe, src_name: &str) -> Result<MediaKind> {
    let by_ext = media_kind_of(src_name)?;
    match kind::refine_with_probe(by_ext, probe.video.is_some()) {
        Kind::Video => Ok(MediaKind::Video),
        _ if probe.has_audio => Ok(MediaKind::Audio),
        _ => bail!("{src_name} has no audio or video stream"),
    }
}

/// [`plan`] runs ffmpeg for this file (it asks which pixel formats [`PLAN_ENCODER`] takes): a
/// video above 8 bits. For any other file the plan is worked out without running anything.
pub fn plan_asks_encoder(probe: &Probe, src_name: &str) -> bool {
    export_kind(probe, src_name).is_ok_and(|kind| kind == MediaKind::Video)
        && ffmpeg::high_depth(probe)
}

/// [`plan`] from an answer already there, running nothing: `x264` is what
/// [`ffmpeg::encoder_pix_fmts`] said of [`PLAN_ENCODER`] (`None`: not asked, or no answer).
pub fn plan_with(
    probe: &Probe,
    src_name: &str,
    x264: Option<&std::collections::HashSet<String>>,
) -> Result<(MediaKind, String, ExportPlan)> {
    let media = export_kind(probe, src_name)?;
    let (_, ext) = stem_ext(src_name);
    let out_ext = ffmpeg::output_ext(ext, media, probe.audio_codec.as_deref());
    let plan = ExportPlan::new(probe, media, &out_ext, x264);
    Ok((media, out_ext, plan))
}

/// A published export: the new file's name and what it did not keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub name: String,
    pub notes: Vec<String>,
}

/// Exports the cut of local file `src` (originally `src_name` in `dir` on `fs`), uploads it as a
/// new sibling and returns its name and notes. `work_root` holds the local export (removed
/// afterwards); `progress` gets 0.0..=1.0 of the encode.
#[allow(clippy::too_many_arguments)]
pub fn cut_and_publish(
    fs: &mut dyn RemoteFs,
    tools: &Tools,
    src: &Path,
    dir: &str,
    src_name: &str,
    req: &CutRequest,
    work_root: &Path,
    progress: &mut dyn FnMut(f64),
) -> Result<Published> {
    let probe = ffmpeg::probe(tools, src)?;
    let (media, out_ext, plan) = plan(tools, &probe, src_name)?;
    if let Some(duration) = probe.duration {
        if req.in_s >= duration {
            bail!("IN {}s is past the end ({duration:.3}s)", req.in_s);
        }
        // ffprobe durations of compressed audio are estimates to a frame or so.
        if req.out_s > duration + 0.05 {
            bail!("OUT {}s is past the end ({duration:.3}s)", req.out_s);
        }
    }
    // ffmpeg rotates frames (display matrix) before the crop filter: crop in displayed pixels.
    let crop = match (req.crop, probe.display, media) {
        (Some(_), _, MediaKind::Audio) => bail!("--crop needs a video stream; {src_name} has none"),
        (Some(r), Some((w, h)), MediaKind::Video) => Some(ffmpeg::fit_crop(r, w, h)?),
        _ => None,
    };
    let (stem, _) = stem_ext(src_name);
    let name = ffmpeg::cut_name(stem, req.in_s, req.out_s, &out_ext);
    let work = work_root.join(random_hex());
    // Held while the export runs: a sopen killed meanwhile leaves the folder to the next
    // start's sweep ([`crate::cache::sweep_stale_jobs`]).
    let _job = crate::cache::JobLock::take(&work)?;
    // The export is private until it is published: an owner-only (0700) work dir.
    crate::cache::private_dir(&work)?;
    let result = (|| -> Result<String> {
        let dst = work.join(&name);
        let args = ffmpeg::export_args(src, &dst, req.in_s, req.out_s, crop, media, &plan)?;
        let args = ffmpeg::adapt_to_encoders(args, &ffmpeg::available_encoders(tools)?)?;
        ffmpeg::run_export(tools, &args, req.out_s - req.in_s, progress)?;
        if out_ext.eq_ignore_ascii_case("mp3") {
            ffmpeg::mp3::mend_encoder_delay(&dst)?;
        }
        fs.write_new_sibling(&dst, dir, &name)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result.map(|name| Published {
        name,
        notes: plan.notes,
    })
}

/// The audio tracks a render of `probe`'s file into a `.out_ext` file carries: all of them, or
/// the first for a container that holds one.
pub fn tracks_for(probe: &Probe, out_ext: &str) -> Vec<ffmpeg::Track> {
    let mut tracks = probe.tracks.clone();
    if ffmpeg::single_audio(out_ext) {
        tracks.truncate(1);
    }
    tracks
}

/// Renders the edit `spec` of `src` into `dst` (spec §7, message 13): one ffmpeg run, or — for
/// an edit that reads more separate stretches of the source than one run may open — lossless
/// passes into `work` and a final one ([`ffmpeg::edit_passes`]). `progress` gets 0.0..=1.0 of
/// all of it; every run has the progress-stall watchdog. A remote file is read through its
/// `render` URL, and a run whose input was cut short fails, whatever ffmpeg's status (06 §7.4).
#[allow(clippy::too_many_arguments)]
pub fn render_edit(
    tools: &Tools,
    src: &Input,
    dst: &Path,
    spec: &EditSpec,
    media: MediaKind,
    plan: &ExportPlan,
    work: &Path,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    render_edit_with(
        tools,
        src,
        dst,
        spec,
        (media, plan),
        work,
        progress,
        ffmpeg::MAX_INPUTS,
    )
}

/// [`render_edit`] that `stopped` stops (07 §10: Esc stops a media Save up to its rename, and
/// Save As's Cancel): asked while each run goes, ffmpeg is killed and the error is
/// [`crate::remote::Cancelled`]. `as_ext`: the final file is written as a `*.ext` whatever
/// `dst` is named ([`ffmpeg::edit_args_as`]: its container said explicitly, `-f <muxer>`).
#[allow(clippy::too_many_arguments)]
pub fn render_edit_stoppable(
    tools: &Tools,
    src: &Input,
    (dst, as_ext): (&Path, Option<&str>),
    spec: &EditSpec,
    (media, plan): (MediaKind, &ExportPlan),
    work: &Path,
    progress: &mut dyn FnMut(f64),
    stopped: &dyn Fn() -> bool,
) -> Result<()> {
    let to = Render {
        dst,
        as_ext,
        work,
        max_inputs: ffmpeg::MAX_INPUTS,
        stopped,
    };
    render(tools, src, spec, (media, plan), &to, progress)
}

/// [`render_edit`] with at most `max_inputs` inputs per run (the tests force passes).
#[allow(clippy::too_many_arguments)]
pub fn render_edit_with(
    tools: &Tools,
    src: &Input,
    dst: &Path,
    spec: &EditSpec,
    (media, plan): (MediaKind, &ExportPlan),
    work: &Path,
    progress: &mut dyn FnMut(f64),
    max_inputs: usize,
) -> Result<()> {
    let to = Render {
        dst,
        as_ext: None,
        work,
        max_inputs,
        stopped: &|| false,
    };
    render(tools, src, spec, (media, plan), &to, progress)
}

/// Where a render goes and what stops it.
struct Render<'a> {
    dst: &'a Path,
    /// The final file's container, when `dst`'s name does not say it.
    as_ext: Option<&'a str>,
    work: &'a Path,
    max_inputs: usize,
    /// Asked while each run goes: true stops it ([`ffmpeg::run_stoppable`]).
    stopped: &'a dyn Fn() -> bool,
}

/// The render itself ([`render_edit`]). The server's cut account is read before and after
/// every ffmpeg run of it, each pass of a render in passes too, and a count that went up fails
/// the render (06 §7.4, W7's rule): ffmpeg exits 0 on an input cut short, and its output is then
/// short.
fn render(
    tools: &Tools,
    src: &Input,
    spec: &EditSpec,
    (media, plan): (MediaKind, &ExportPlan),
    to: &Render,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    let src = src.of_kind(crate::stream::http::Kind::Render);
    let passes = ffmpeg::edit_passes(spec, &src, to.max_inputs)?;
    let total: f64 = passes.iter().map(EditSpec::length).sum::<f64>().max(1e-9);
    let encoders = ffmpeg::available_encoders(tools)?;
    let mut files: Vec<Input> = vec![src.clone()];
    let mut done = 0.0;
    for (k, pass) in passes.iter().enumerate() {
        let last = k + 1 == passes.len();
        let out = if last {
            to.dst.to_path_buf()
        } else {
            to.work.join(format!("pass-{k}.mkv"))
        };
        let inputs: Vec<&Input> = files.iter().collect();
        let encode = if last {
            Encode::Final
        } else {
            Encode::Lossless
        };
        let as_ext = if last { to.as_ext } else { None };
        let args = ffmpeg::edit_args_as(&inputs, &out, as_ext, pass, media, plan, encode)?;
        let args = ffmpeg::assemble(tools, args, to.work, &format!("graph-{k}.txt"))?;
        let args = ffmpeg::adapt_to_encoders(args, &encoders)?;
        let length = pass.length();
        let before = src.cuts();
        let ran = ffmpeg::run_stoppable(
            tools,
            &args,
            length,
            &mut |f| progress(((done + f * length) / total).clamp(0.0, 1.0)),
            ffmpeg::STALL_LIMIT,
            ffmpeg::Watched {
                stopped: to.stopped,
                fed: &|| src.fed(),
                now: &std::time::Instant::now,
            },
        );
        if let Some(why) = src.cut_since(before) {
            bail!("{why}; the render was stopped");
        }
        // ffmpeg's words name the stream's URL: said as the file.
        ran.map_err(|e| match crate::remote::is_cancelled(&e) {
            true => e,
            false => anyhow::anyhow!("{}", src.said(&format!("{e:#}"))),
        })?;
        done += length;
        if !last {
            files.push(Input::path(&out));
        }
    }
    let ext = match to.as_ext {
        Some(ext) => ext,
        None => to.dst.extension().and_then(|e| e.to_str()).unwrap_or(""),
    };
    if ext.eq_ignore_ascii_case("mp3") {
        ffmpeg::mp3::mend_encoder_delay(to.dst)?;
    }
    progress(1.0);
    Ok(())
}

/// An export's Cancel against its publishing, decided once (06 §7.4). The boundary is the
/// decision to publish, taken right before the step that gives the new name: the link of the
/// uploaded temp, or — on a server that cannot link — the write straight into the new name,
/// decided before that write begins. A Cancel that comes first wins: ffmpeg is killed, or the
/// upload stops, its temp is removed and nothing is linked. One that comes after the decision
/// is too late, even while the link or the direct write is still going: the result names the
/// sibling.
#[derive(Debug, Default)]
pub struct Stop(std::sync::atomic::AtomicU8);

const RUNNING: u8 = 0;
const CANCELLED: u8 = 1;
const PUBLISHING: u8 = 2;

impl Stop {
    /// Cancel: true when it came in time and nothing will be published; false once the
    /// publishing has begun.
    pub fn cancel(&self) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        match self.0.compare_exchange(RUNNING, CANCELLED, SeqCst, SeqCst) {
            Ok(_) => true,
            Err(now) => now == CANCELLED,
        }
    }

    pub fn cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst) == CANCELLED
    }

    /// Tests: the publishing begins.
    #[cfg(test)]
    pub(crate) fn publish_for_tests(&self) -> bool {
        self.publish()
    }

    /// The new name is about to be given: false when a Cancel came first.
    fn publish(&self) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        match self.0.compare_exchange(RUNNING, PUBLISHING, SeqCst, SeqCst) {
            Ok(_) => true,
            Err(now) => now == PUBLISHING,
        }
    }
}

/// The export's remote while it publishes ([`RemoteFs::write_new_sibling`] runs through it):
/// the publishing — the link of the uploaded temp, or the direct write where the server cannot
/// link — is where [`Stop`] decides. A Cancel stops the temp's upload between chunks; once one
/// has come, nothing is created and nothing is linked: the temp is removed and no name is taken.
/// Everything else passes through.
struct Vetoed<'a> {
    fs: &'a mut dyn RemoteFs,
    stop: &'a Stop,
}

impl crate::remote::IntoBoxed for Vetoed<'_> {
    fn into_boxed(self: Box<Self>) -> Box<dyn RemoteFs + Send> {
        unreachable!("an export's publishing never hands its connection over")
    }
}

impl RemoteFs for Vetoed<'_> {
    fn stat_opt(&mut self, path: &str) -> Result<Option<crate::remote::Stat>> {
        self.fs.stat_opt(path)
    }
    fn lstat_opt(&mut self, path: &str) -> Result<Option<crate::remote::Stat>> {
        self.fs.lstat_opt(path)
    }
    fn realpath(&mut self, path: &str) -> Result<String> {
        self.fs.realpath(path)
    }
    fn read_head(&mut self, path: &str, max: usize) -> Result<Vec<u8>> {
        self.fs.read_head(path, max)
    }
    fn list_dir(&mut self, path: &str) -> Result<Vec<String>> {
        self.fs.list_dir(path)
    }
    fn list_entries(&mut self, path: &str) -> Result<Vec<crate::remote::Entry>> {
        self.fs.list_entries(path)
    }
    fn free_space(&mut self, path: &str) -> Option<u64> {
        self.fs.free_space(path)
    }
    fn read_to(
        &mut self,
        path: &str,
        out: &mut dyn std::io::Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        self.fs.read_to(path, out, progress)
    }
    fn create_from(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<crate::remote::Like>,
    ) -> std::result::Result<crate::remote::Uploaded, crate::remote::CreateError> {
        // Without links the file is written under its new name: that write is the publishing.
        let refused = if self.fs.can_link() {
            self.stop.cancelled()
        } else {
            !self.stop.publish()
        };
        if refused {
            return Err(crate::remote::CreateError::new(
                crate::remote::Created::No,
                anyhow::anyhow!(crate::remote::Cancelled),
            ));
        }
        // A Cancel during the upload stops it between chunks: the temp, ours, is removed and
        // nothing is linked. The direct write is the publishing itself, never stopped.
        let stop = self.stop;
        let linking = self.fs.can_link();
        self.fs
            .create_from_stoppable(local, path, like, &|| linking && stop.cancelled())
    }
    fn set_mode(&mut self, path: &str, mode: u32) -> Result<()> {
        self.fs.set_mode(path, mode)
    }
    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        self.fs.rename_over(from, to)
    }
    fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
        if !self.stop.publish() {
            return Err(anyhow::anyhow!(crate::remote::Cancelled));
        }
        self.fs.link_new(from, to)
    }
    fn can_link(&self) -> bool {
        self.fs.can_link()
    }
    fn can_replace(&self) -> bool {
        self.fs.can_replace()
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.fs.remove(path)
    }
    fn hash_check_limit(&self) -> u64 {
        self.fs.hash_check_limit()
    }
}

/// The export of a timeline's `[in_s, out_s]` (`spec` already cut to it) as a new sibling
/// `<stem>.cut-<in>-<out>.<ext>` — the window's Export. `stop` cancels it ([`Stop`]): during
/// the render ffmpeg is killed and the local render removed; during the upload the upload stops,
/// its temp is removed and nothing is linked; the error is then [`crate::remote::Cancelled`].
#[allow(clippy::too_many_arguments)]
pub fn render_and_publish(
    fs: &mut dyn RemoteFs,
    tools: &Tools,
    src: &Input,
    dir: &str,
    src_name: &str,
    spec: &EditSpec,
    (in_s, out_s): (f64, f64),
    work_root: &Path,
    progress: &mut dyn FnMut(f64),
    stop: &Stop,
) -> Result<Published> {
    let src = src.of_kind(crate::stream::http::Kind::Render);
    let probe = ffmpeg::probe_input(tools, &src, src_name)?;
    let (media, out_ext, plan) = plan(tools, &probe, src_name)?;
    let mut spec = spec.clone();
    // The crop is in the picture as shown: a turned input's (VW-orient) — its absolute
    // rotation sets the shown size from the coded one — else the file's own.
    let shown = match src.display() {
        Some((_, ccw)) => probe.video.map(|(w, h)| match ccw.rem_euclid(180) {
            90 => (h, w),
            _ => (w, h),
        }),
        None => probe.display,
    };
    spec.crop = match (spec.crop, shown, media) {
        (Some(_), _, MediaKind::Audio) => bail!("--crop needs a video stream; {src_name} has none"),
        (Some(r), Some((w, h)), MediaKind::Video) => Some(ffmpeg::fit_crop(r, w, h)?),
        _ => None,
    };
    let (stem, _) = stem_ext(src_name);
    let name = ffmpeg::cut_name(stem, in_s, out_s, &out_ext);
    let work = work_root.join(random_hex());
    let _job = crate::cache::JobLock::take(&work)?;
    crate::cache::private_dir(&work)?;
    let result = (|| -> Result<String> {
        let dst = work.join(&name);
        let to = Render {
            dst: &dst,
            as_ext: None,
            work: &work,
            max_inputs: ffmpeg::MAX_INPUTS,
            stopped: &|| stop.cancelled(),
        };
        render(tools, &src, &spec, (media, &plan), &to, progress)?;
        Vetoed { fs, stop }.write_new_sibling(&dst, dir, &name)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result.map(|name| Published {
        name,
        notes: edit_notes(&plan, &probe, &spec),
    })
}

/// What an edited output does not keep: the plan's notes, and the chapters (an edit moves them).
pub fn edit_notes(plan: &ExportPlan, probe: &Probe, spec: &EditSpec) -> Vec<String> {
    let mut notes = plan.notes.clone();
    let _ = spec;
    if !probe.chapters.is_empty() {
        let n = probe.chapters.len();
        notes.push(format!(
            "{n} chapter{} not kept (the edit moves them)",
            if n == 1 { "" } else { "s" }
        ));
    }
    notes
}

#[cfg(test)]
pub(crate) mod edit_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::LocalFs;
    use std::process::Command;

    /// ffmpeg + ffprobe, or `None` with the reason printed. `SOPEN_REQUIRE_FFMPEG=1` (CI) turns
    /// a missing ffmpeg into a failure instead of a skip.
    fn tools_or_skip() -> Option<Tools> {
        match ffmpeg::resolve() {
            Ok(t) => Some(t),
            Err(e) if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
                panic!("SOPEN_REQUIRE_FFMPEG is set but {e}")
            }
            Err(e) => {
                eprintln!("skipping ffmpeg end-to-end test: {e}");
                None
            }
        }
    }

    fn generate(tools: &Tools, dst: &Path, inputs: &[&str], codec: &[&str]) {
        let mut cmd = Command::new(&tools.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
        for input in inputs {
            cmd.args(["-f", "lavfi", "-i", input]);
        }
        let status = cmd.args(codec).arg(dst).status().unwrap();
        assert!(status.success(), "generating {}", dst.display());
    }

    fn cut_one(
        tools: &Tools,
        dir: &Path,
        name: &str,
        crop: Option<Rect>,
    ) -> (String, ffmpeg::Probe) {
        let mut fs = LocalFs::new();
        let src = dir.join(name);
        let req = CutRequest {
            in_s: 1.0,
            out_s: 3.0,
            crop,
        };
        let mut last = 0.0;
        let out = cut_and_publish(
            &mut fs,
            tools,
            &src,
            dir.to_str().unwrap(),
            name,
            &req,
            &dir.join("work"),
            &mut |f| last = f,
        )
        .unwrap();
        assert_eq!(last, 1.0, "progress reaches the end");
        // The local export lived in an owner-only work dir (meaningful under a permissive umask:
        // `video_cut_with_crop` runs under 022).
        use std::os::unix::fs::PermissionsExt;
        let work = std::fs::metadata(dir.join("work")).unwrap().permissions();
        assert_eq!(work.mode() & 0o777, 0o700);
        let out = out.name;
        let probe = ffmpeg::probe(tools, dir.join(&out)).unwrap();
        let d = probe.duration.unwrap();
        assert!((d - 2.0).abs() <= 0.1, "{out}: duration {d}");
        (out, probe)
    }

    const SINE: &str = "sine=frequency=440:duration=4";

    /// `plain` re-muxed to display rotated by 90°, decided by ffprobe's own output (not by
    /// the probe under test); then this module's probe of it.
    fn rotated_copy(tools: &Tools, plain: &Path, dst: &Path) -> Option<ffmpeg::Probe> {
        ffmpeg::fixtures::rotated_copy(tools, plain, dst)
            .then(|| ffmpeg::probe(tools, dst).expect("the app probes a fixture ffprobe reads"))
    }

    #[test]
    fn video_cut_with_crop() {
        // Also where `cut_one`'s work-dir mode check means something (see the helper).
        if crate::testutil::rerun_under_umask_022("cut::tests::video_cut_with_crop") {
            return;
        }
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        generate(
            &tools,
            &tmp.path().join("v.mp4"),
            &["testsrc2=size=640x360:rate=30:duration=4", SINE],
            &[
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ],
        );
        let crop = Rect {
            x: 100,
            y: 50,
            w: 320,
            h: 180,
        };
        let (name, probe) = cut_one(&tools, tmp.path(), "v.mp4", Some(crop));
        assert_eq!(name, "v.cut-1-3.mp4");
        assert_eq!(probe.video, Some((320, 180)));
        assert!(probe.has_audio);
        assert!(!tmp.path().join("work").read_dir().unwrap().any(|_| true));
    }

    #[test]
    fn mp3_cut_never_overwrites() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        generate(
            &tools,
            &tmp.path().join("t.mp3"),
            &[SINE],
            &["-c:a", "libmp3lame"],
        );
        let (first, probe) = cut_one(&tools, tmp.path(), "t.mp3", None);
        assert_eq!(first, "t.cut-1-3.mp3");
        assert_eq!(probe.video, None);
        let (second, _) = cut_one(&tools, tmp.path(), "t.mp3", None);
        assert_eq!(second, "t.cut-1-3-1.mp3");
    }

    #[test]
    fn wav_cut() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        generate(&tools, &tmp.path().join("a.wav"), &[SINE], &[]);
        let (name, probe) = cut_one(&tools, tmp.path(), "a.wav", None);
        assert_eq!(name, "a.cut-1-3.wav");
        assert_eq!(probe.audio_codec.as_deref(), Some("pcm_s16le"));
    }

    /// Audio-only files in video containers, and PCM depth: the source codec is kept (spec §7).
    #[test]
    fn audio_only_sources_keep_codec_and_container() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let cases = [
            ("a.mp4", "aac", "a.cut-1-3.mp4", "aac"),
            ("b.webm", "libopus", "b.cut-1-3.webm", "opus"),
            ("c.wav", "pcm_s24le", "c.cut-1-3.wav", "pcm_s24le"),
        ];
        for (src, encoder, want_name, want_codec) in cases {
            generate(&tools, &tmp.path().join(src), &[SINE], &["-c:a", encoder]);
            let (name, probe) = cut_one(&tools, tmp.path(), src, None);
            assert_eq!(name, want_name);
            assert_eq!(probe.video, None, "{name}");
            assert_eq!(probe.audio_codec.as_deref(), Some(want_codec), "{name}");
        }
    }

    /// A phone video stored 640x360 with a 90° display matrix shows as 360x640; `--crop` is in
    /// the displayed pixels because ffmpeg rotates before the crop filter.
    #[test]
    fn crop_is_checked_against_the_rotated_frame() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let plain = tmp.path().join("plain.mp4");
        generate(
            &tools,
            &plain,
            &["testsrc2=size=640x360:rate=30:duration=4"],
            &["-c:v", "libx264", "-pix_fmt", "yuv420p"],
        );
        let Some(src) = rotated_copy(&tools, &plain, &tmp.path().join("r.mp4")) else {
            return; // this ffmpeg cannot tag a fixture as rotated (said by `rotated_copy`)
        };
        assert_eq!(src.video, Some((640, 360)));
        // 90 from the display matrix; older ffprobe reports the tag's matrix as -90 = 270.
        assert!(matches!(src.rotation, 90 | 270), "{}", src.rotation);
        assert_eq!(src.display, Some((360, 640)));

        let crop = Rect {
            x: 10,
            y: 20,
            w: 300,
            h: 600,
        };
        let (_, out) = cut_one(&tools, tmp.path(), "r.mp4", Some(crop));
        assert_eq!(out.display, Some((300, 600)));
        let too_wide = Rect {
            x: 0,
            y: 0,
            w: 400,
            h: 100,
        };
        let err = cut_and_publish(
            &mut LocalFs::new(),
            &tools,
            &tmp.path().join("r.mp4"),
            tmp.path().to_str().unwrap(),
            "r.mp4",
            &CutRequest {
                in_s: 1.0,
                out_s: 2.0,
                crop: Some(too_wide),
            },
            &tmp.path().join("work"),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("360x640"), "{err}");
    }

    /// `.ts` is MPEG-TS here (TypeScript is text and never reaches cut).
    #[test]
    fn transport_stream_cut() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        generate(
            &tools,
            &tmp.path().join("t.ts"),
            &["testsrc2=size=320x240:rate=30:duration=4", SINE],
            &[
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ],
        );
        let head = std::fs::read(tmp.path().join("t.ts")).unwrap();
        assert_eq!(kind::classify("t.ts", || head, 1 << 20), Kind::Video);
        let (name, probe) = cut_one(&tools, tmp.path(), "t.ts", None);
        assert_eq!(name, "t.cut-1-3.ts");
        assert_eq!(probe.video, Some((320, 240)));
    }

    #[test]
    fn refuses_bad_requests() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        generate(&tools, &tmp.path().join("a.wav"), &[SINE], &[]);
        let mut fs = LocalFs::new();
        let dir = tmp.path().to_str().unwrap();
        let mut run = |req: CutRequest| {
            cut_and_publish(
                &mut fs,
                &tools,
                &tmp.path().join("a.wav"),
                dir,
                "a.wav",
                &req,
                &tmp.path().join("work"),
                &mut |_| {},
            )
            .unwrap_err()
            .to_string()
        };
        let past = run(CutRequest {
            in_s: 1.0,
            out_s: 9.0,
            crop: None,
        });
        assert!(past.contains("past the end"), "{past}");
        let crop = run(CutRequest {
            in_s: 1.0,
            out_s: 2.0,
            crop: Some(Rect {
                x: 0,
                y: 0,
                w: 2,
                h: 2,
            }),
        });
        assert!(crop.contains("needs a video stream"), "{crop}");
        assert!(media_kind_of("notes.txt").is_err());
        assert_eq!(media_kind_of("x.MOV").unwrap(), Kind::Video);
        assert_eq!(media_kind_of("x.ts").unwrap(), Kind::Video);
    }

    /// ffmpeg with `args` after the global flags; false (with the reason printed) when this
    /// ffmpeg cannot make the fixture.
    fn make(tools: &Tools, args: &[&str], what: &str) -> bool {
        let out = Command::new(&tools.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
            .args(args)
            .output()
            .unwrap();
        if !out.status.success() {
            eprintln!(
                "skipping: this ffmpeg cannot make {what}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        out.status.success()
    }

    fn publish(tools: &Tools, dir: &Path, name: &str) -> (Published, ffmpeg::Probe) {
        let req = CutRequest {
            in_s: 1.0,
            out_s: 3.0,
            crop: None,
        };
        let published = cut_and_publish(
            &mut LocalFs::new(),
            tools,
            &dir.join(name),
            dir.to_str().unwrap(),
            name,
            &req,
            &dir.join("work"),
            &mut |_| {},
        )
        .unwrap();
        let probe = ffmpeg::probe(tools, dir.join(&published.name)).unwrap();
        (published, probe)
    }

    /// Two audio tracks (440 Hz and 880 Hz) and a subtitle track: the export keeps both audio
    /// tracks and says that the subtitle track is not kept.
    #[test]
    fn every_audio_stream_is_kept_and_subtitles_are_reported() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let srt = tmp.path().join("s.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:03,500\nhello\n\n").unwrap();
        let src = tmp.path().join("two.mkv");
        let ok = make(
            &tools,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=25:duration=4",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=4",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=880:duration=4",
                "-i",
                srt.to_str().unwrap(),
                "-map",
                "0",
                "-map",
                "1",
                "-map",
                "2",
                "-map",
                "3",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-c:s",
                "srt",
                src.to_str().unwrap(),
            ],
            "an mkv with two audio tracks and subtitles",
        );
        assert!(ok, "fixture");
        let probe = ffmpeg::probe(&tools, &src).unwrap();
        assert_eq!(probe.audio_streams, 2);
        assert_eq!(probe.dropped, ["subtitle"]);
        let (published, out) = publish(&tools, tmp.path(), "two.mkv");
        assert_eq!(published.name, "two.cut-1-3.mkv");
        assert_eq!(out.audio_streams, 2, "both audio tracks exported");
        assert_eq!(published.notes, ["not kept: 1 subtitle stream"]);
    }

    /// A 10-bit source exports 10-bit where libx264 has it, else says "exported as 8-bit".
    #[test]
    fn ten_bit_source_keeps_its_depth_or_says_so() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("deep.mp4");
        let made = make(
            &tools,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=25:duration=4",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p10le",
                src.to_str().unwrap(),
            ],
            "a 10-bit H.264 fixture (libx264 without 10-bit)",
        );
        if !made {
            return;
        }
        let probe = ffmpeg::probe(&tools, &src).unwrap();
        assert!(
            ffmpeg::high_depth(&probe),
            "{:?} {:?}",
            probe.pix_fmt,
            probe.bits
        );
        let (published, out) = publish(&tools, tmp.path(), "deep.mp4");
        let ten = ffmpeg::encoder_pix_fmts(&tools, "libx264")
            .unwrap()
            .contains("yuv420p10le");
        if ten {
            assert_eq!(out.pix_fmt.as_deref(), Some("yuv420p10le"));
            assert!(published.notes.is_empty(), "{:?}", published.notes);
        } else {
            assert_eq!(out.pix_fmt.as_deref(), Some("yuv420p"));
            assert!(published.notes[0].contains("exported as 8-bit"));
        }
    }

    /// A 12-bit source (FFV1 yuv422p12le) exports at 10 bits (or 8) and says it lost depth.
    #[test]
    fn twelve_bit_source_says_it_was_exported_with_fewer_bits() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("deep12.mkv");
        let made = make(
            &tools,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x120:rate=25:duration=4",
                "-c:v",
                "ffv1",
                "-pix_fmt",
                "yuv422p12le",
                src.to_str().unwrap(),
            ],
            "a 12-bit FFV1 fixture",
        );
        if !made {
            return;
        }
        let probe = ffmpeg::probe(&tools, &src).unwrap();
        assert_eq!(ffmpeg::source_bits(&probe), Some(12), "{:?}", probe.pix_fmt);
        let (published, out) = publish(&tools, tmp.path(), "deep12.mkv");
        let ten = ffmpeg::encoder_pix_fmts(&tools, "libx264")
            .unwrap()
            .contains("yuv420p10le");
        if ten {
            assert_eq!(out.pix_fmt.as_deref(), Some("yuv420p10le"));
            assert_eq!(published.notes, ["exported as 10-bit (source is 12-bit)"]);
        } else {
            assert_eq!(
                published.notes,
                ["exported as 8-bit (source is 12-bit; this ffmpeg's libx264 has no 10-bit)"]
            );
        }
    }

    /// An alpha source (FFV1 yuva420p) exports without alpha and says so.
    #[test]
    fn alpha_source_says_alpha_is_dropped() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("alpha.mkv");
        let made = make(
            &tools,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x120:rate=25:duration=4",
                "-vf",
                "format=yuva420p",
                "-c:v",
                "ffv1",
                "-pix_fmt",
                "yuva420p",
                src.to_str().unwrap(),
            ],
            "an FFV1 yuva420p fixture",
        );
        if !made {
            return;
        }
        let probe = ffmpeg::probe(&tools, &src).unwrap();
        assert_eq!(probe.pix_fmt.as_deref(), Some("yuva420p"));
        let (published, out) = publish(&tools, tmp.path(), "alpha.mkv");
        assert_eq!(out.pix_fmt.as_deref(), Some("yuv420p"));
        assert_eq!(published.notes, ["alpha is dropped (H.264 has no alpha)"]);
    }

    /// Colour tags the source sets travel with the export.
    #[test]
    fn colour_tags_are_carried() {
        let Some(tools) = tools_or_skip() else { return };
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("tagged.mp4");
        let made = make(
            &tools,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x120:rate=25:duration=4",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-color_range",
                "tv",
                src.to_str().unwrap(),
            ],
            "a colour-tagged fixture",
        );
        if !made {
            return;
        }
        let probe = ffmpeg::probe(&tools, &src).unwrap();
        assert!(!probe.color.is_empty(), "fixture has tags");
        let (_, out) = publish(&tools, tmp.path(), "tagged.mp4");
        assert_eq!(out.color, probe.color);
    }
}
