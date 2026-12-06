//! Resume (`.prd/17-player.md` §5, PL-loop-list): a video or a sound opened again starts where
//! it was left — kept in sopen's state folder (`SOPEN_STATE_DIR`, else XDG state:
//! [`crate::cache::dirs`]) as `resume.json`, one entry a file, keyed by its host, its path, its
//! size and its modification time (a file changed since is another file), the place in its
//! source's seconds. Only a place more than [`MARGIN`] in and more than [`MARGIN`] before the end
//! is kept; one outside that forgets the file's entry, so a file watched to its end starts from
//! the start. Entries older than [`KEPT_FOR`] are dropped at every write and never read. Written
//! when a window closes or its file is replaced (`<` / `>`, a drop), never every pass: in one
//! step — a new file in the folder, renamed over the old one — so a reader never sees half of
//! one; and one write at a time, under the folder's `resume.lock` ([`LOCK`]), so two sopens
//! closing at once both keep their place. What a window of the file browser is offered comes
//! through its context ([`offer`]); a window of its own is told by its opener; none (a test's)
//! reads and writes nothing.

use anyhow::{Context as _, Result};
use eframe::egui;
use serde_json::{json, Value};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The state folder's file of places.
pub const FILE: &str = "resume.json";
/// The state folder's lock of [`FILE`]: held by a write from its read to its rename.
pub const LOCK: &str = "resume.lock";
/// How long a write waits for another sopen's before it keeps nothing (said in the debug log).
const LOCK_WAIT: Duration = Duration::from_secs(1);
/// How far into a file, and how far before its end, a place must be to be kept (seconds).
pub const MARGIN: f64 = 5.0;
/// How long an entry is kept since it was last written.
pub const KEPT_FOR: Duration = Duration::from_secs(90 * 24 * 60 * 60);

/// Which file a place is of: its host (`cache::host_key`: `local` for this machine), its path
/// there, its size and its modification time.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub host: String,
    pub path: String,
    pub size: u64,
    pub mtime: SystemTime,
}

impl Key {
    /// The fields an entry holds of the key.
    fn fields(&self) -> (String, String, u64, u64, u32) {
        let since = (self.mtime.duration_since(SystemTime::UNIX_EPOCH)).unwrap_or_default();
        let (host, path) = (self.host.clone(), self.path.clone());
        (host, path, self.size, since.as_secs(), since.subsec_nanos())
    }

    fn is(&self, entry: &Value) -> bool {
        let (_, _, size, secs, nanos) = self.fields();
        self.same_file(entry)
            && entry["size"].as_u64() == Some(size)
            && entry["mtime_s"].as_u64() == Some(secs)
            && entry["mtime_ns"].as_u64() == Some(u64::from(nanos))
    }

    /// The same host and path, whatever its size and time: an entry the next write replaces.
    fn same_file(&self, entry: &Value) -> bool {
        entry["host"].as_str() == Some(&self.host) && entry["path"].as_str() == Some(&self.path)
    }
}

/// Whether a place `at` (seconds) of a file `length` long is kept: more than [`MARGIN`] in and
/// more than [`MARGIN`] before the end.
pub fn worth(at: f64, length: f64) -> bool {
    at > MARGIN && at < length - MARGIN
}

/// The entries of the file in `dir` that are still kept at `now` (none: no file, or one that
/// does not read).
fn entries(dir: &Path, now: SystemTime) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(dir.join(FILE)) else {
        return Vec::new();
    };
    let Ok(Value::Array(all)) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let oldest = (now.checked_sub(KEPT_FOR).unwrap_or(SystemTime::UNIX_EPOCH))
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    (all.into_iter())
        .filter(|e| e["saved"].as_u64().is_some_and(|s| s >= oldest))
        .collect()
}

/// Where the file `key` names was left, in its source's seconds — kept at `now`, and worth
/// starting at in a file `length` long ([`worth`]).
pub fn read(dir: &Path, key: &Key, length: f64, now: SystemTime) -> Option<f64> {
    let entries = entries(dir, now);
    let at = entries.iter().find(|e| key.is(e))?["at"].as_f64()?;
    worth(at, length).then_some(at)
}

/// `key`'s place is `at` from now on (`None`: forgotten), written at `now`; entries older than
/// [`KEPT_FOR`] and the file's earlier one (any size and time) go.
pub fn write(dir: &Path, key: &Key, at: Option<f64>, now: SystemTime) -> Result<()> {
    write_waiting(dir, key, at, now, LOCK_WAIT)
}

/// [`write`], waiting up to `wait` for another writer's lock (tests: none, or a hang's ceiling).
fn write_waiting(
    dir: &Path,
    key: &Key,
    at: Option<f64>,
    now: SystemTime,
    wait: Duration,
) -> Result<()> {
    // Nothing to forget where nothing was ever kept.
    if at.is_none() && !dir.join(FILE).exists() {
        return Ok(());
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("cannot make {}", dir.display()))?;
    let _held = locked(dir, wait)?;
    let mut kept = entries(dir, now);
    let before = kept.len();
    kept.retain(|e| !key.same_file(e));
    if at.is_none() && kept.len() == before {
        return Ok(());
    }
    if let Some(at) = at {
        let (host, path, size, secs, nanos) = key.fields();
        let saved = (now.duration_since(SystemTime::UNIX_EPOCH)).unwrap_or_default();
        kept.push(json!({
            "host": host,
            "path": path,
            "size": size,
            "mtime_s": secs,
            "mtime_ns": nanos,
            "at": at,
            "saved": saved.as_secs(),
        }));
    }
    let temp = dir.join(format!(".{FILE}.{}", std::process::id()));
    let text = serde_json::to_string(&Value::Array(kept))?;
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
    let renamed = written.and_then(|()| std::fs::rename(&temp, dir.join(FILE)));
    if renamed.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    renamed.with_context(|| format!("cannot write {}", dir.join(FILE).display()))
}

/// The folder's [`LOCK`], taken: waited for up to `wait` ([`LOCK_WAIT`]) while another sopen
/// writes — tried once at least.
fn locked(dir: &Path, wait: Duration) -> Result<crate::cache::Locked> {
    let path = dir.join(LOCK);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let began = std::time::Instant::now();
    loop {
        let tried = crate::cache::Locked::try_take(file.try_clone()?);
        if let Some(held) = tried.with_context(|| format!("cannot lock {}", path.display()))? {
            return Ok(held);
        }
        anyhow::ensure!(
            began.elapsed() < wait,
            "{} is held by another sopen",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The status row's words for a place (`12:34`, `1:02:03`): whole seconds.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", (s / 60) % 60, s % 60),
    }
}

/// The state folder offered to the media windows a context shows ([`offer`]), and whether they
/// write to it.
#[derive(Clone)]
struct Offered(PathBuf, bool);

fn offered_id() -> egui::Id {
    egui::Id::unique("sopen-resume-dir")
}

/// The media windows `ctx` shows keep their places in `dir` from its next pass on (the file
/// browser's: its state folder) — read only (`writes` false) in a scripted run, whose playhead
/// is its script's.
pub fn offer(ctx: &egui::Context, dir: &Path, writes: bool) {
    ctx.data_mut(|d| d.insert_temp(offered_id(), Offered(dir.to_path_buf(), writes)));
}

/// Where `ctx`'s media windows keep their places ([`offer`]), and whether they write there:
/// none, nowhere.
pub fn offered(ctx: &egui::Context) -> Option<(PathBuf, bool)> {
    ctx.data(|d| d.get_temp::<Offered>(offered_id()))
        .map(|o| (o.0, o.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(path: &str, size: u64, secs: u64) -> Key {
        Key {
            host: "local".to_string(),
            path: path.to_string(),
            size,
            mtime: SystemTime::UNIX_EPOCH + Duration::from_secs(secs),
        }
    }

    const NOW: Duration = Duration::from_secs(1_800_000_000);

    /// Written, then read back; another file, or this one changed (its size, its time), reads
    /// nothing; a second write replaces the first; the file is the owner's only (0600) and
    /// nothing is left beside it.
    #[test]
    fn a_place_written_is_read_back_for_that_file_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("state");
        let now = SystemTime::UNIX_EPOCH + NOW;
        let a = key("/v/a.mkv", 100, 7);
        write(&dir, &a, Some(12.5), now).unwrap();
        assert_eq!(read(&dir, &a, 60.0, now), Some(12.5));
        assert_eq!(read(&dir, &key("/v/b.mkv", 100, 7), 60.0, now), None);
        assert_eq!(
            read(&dir, &key("/v/a.mkv", 101, 7), 60.0, now),
            None,
            "size"
        );
        assert_eq!(
            read(&dir, &key("/v/a.mkv", 100, 8), 60.0, now),
            None,
            "time"
        );
        let remote = Key {
            host: "box".to_string(),
            ..a.clone()
        };
        assert_eq!(read(&dir, &remote, 60.0, now), None, "another host");
        write(&dir, &a, Some(30.0), now).unwrap();
        assert_eq!(read(&dir, &a, 60.0, now), Some(30.0));
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert_eq!(text.matches("/v/a.mkv").count(), 1, "one entry: {text}");
        let mode = std::fs::metadata(dir.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let mut names: Vec<String> = (std::fs::read_dir(&dir).unwrap())
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, [FILE, LOCK], "no temp left");
    }

    /// The folder's lock, held as another sopen holds it while it writes.
    fn hold_lock(dir: &Path) -> crate::cache::Locked {
        let file = std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK))
            .unwrap();
        crate::cache::Locked::take(file).unwrap()
    }

    /// One write at a time (the folder's `resume.lock`): while another holds it, a write that
    /// may not wait keeps nothing and says why — whatever the pace; once it is let go, it writes.
    #[test]
    fn a_write_while_the_lock_is_held_keeps_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let now = SystemTime::UNIX_EPOCH + NOW;
        let (a, b) = (key("/v/a.mkv", 1, 1), key("/v/b.mkv", 1, 1));
        write(tmp.path(), &a, Some(10.0), now).unwrap();
        let held = hold_lock(tmp.path());
        let refused = write_waiting(tmp.path(), &b, Some(20.0), now, Duration::ZERO);
        let refused = format!("{:#}", refused.unwrap_err());
        assert!(refused.contains("held by another sopen"), "{refused}");
        assert_eq!(read(tmp.path(), &b, 60.0, now), None, "nothing written");
        drop(held);
        write_waiting(tmp.path(), &b, Some(20.0), now, Duration::ZERO).unwrap();
        assert_eq!(read(tmp.path(), &b, 60.0, now), Some(20.0));
    }

    /// A write that may wait waits for the lock: held, its place is not written; let go, the
    /// writer finishes and it is. Four writers at once, each free to wait as long as a hang's
    /// ceiling, keep every place.
    #[test]
    fn a_write_waits_for_the_lock_and_writers_at_once_keep_every_place() {
        let tmp = tempfile::tempdir().unwrap();
        let now = SystemTime::UNIX_EPOCH + NOW;
        let dir = tmp.path().to_path_buf();
        let held = hold_lock(&dir);
        let writer = {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let b = key("/v/b.mkv", 1, 1);
                write_waiting(&dir, &b, Some(20.0), now, crate::gui::testkit::HANG)
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(
            read(&dir, &key("/v/b.mkv", 1, 1), 60.0, now),
            None,
            "it waits"
        );
        drop(held);
        writer.join().unwrap().unwrap();
        assert_eq!(read(&dir, &key("/v/b.mkv", 1, 1), 60.0, now), Some(20.0));
        let writers: Vec<_> = (0..4)
            .map(|n| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    for i in 0..10 {
                        let k = key(&format!("/v/{n}-{i}.mkv"), 1, 1);
                        let wait = crate::gui::testkit::HANG;
                        write_waiting(&dir, &k, Some(30.0), now, wait).unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        for n in 0..4 {
            for i in 0..10 {
                let k = key(&format!("/v/{n}-{i}.mkv"), 1, 1);
                assert_eq!(read(&dir, &k, 60.0, now), Some(30.0), "{n}-{i}");
            }
        }
    }

    /// The 5 s guards: a place at most 5 s in, or at most 5 s before the end, is not one to
    /// start at — and written so, it forgets the file's entry.
    #[test]
    fn the_five_second_guards() {
        assert!(!worth(5.0, 60.0) && worth(5.01, 60.0));
        assert!(worth(54.99, 60.0) && !worth(55.0, 60.0));
        assert!(!worth(3.0, 8.0) && !worth(6.0, 8.0), "a short file: none");
        let tmp = tempfile::tempdir().unwrap();
        let now = SystemTime::UNIX_EPOCH + NOW;
        let a = key("/v/a.mkv", 100, 7);
        write(tmp.path(), &a, Some(20.0), now).unwrap();
        assert_eq!(read(tmp.path(), &a, 22.0, now), None, "near the end");
        write(tmp.path(), &a, None, now).unwrap();
        assert_eq!(read(tmp.path(), &a, 60.0, now), None, "forgotten");
    }

    /// Forgotten after 90 days: an entry written 90 days and a second before `now` is not read,
    /// and the next write drops it; one written within 90 days is read.
    #[test]
    fn an_entry_older_than_90_days_is_forgotten() {
        let tmp = tempfile::tempdir().unwrap();
        let now = SystemTime::UNIX_EPOCH + NOW;
        let (a, b) = (key("/v/a.mkv", 1, 1), key("/v/b.mkv", 1, 1));
        let then = now - KEPT_FOR - Duration::from_secs(1);
        write(tmp.path(), &a, Some(10.0), then).unwrap();
        write(tmp.path(), &b, Some(10.0), now - KEPT_FOR).unwrap();
        assert_eq!(
            read(tmp.path(), &a, 60.0, now),
            None,
            "90 days and a second"
        );
        assert_eq!(read(tmp.path(), &b, 60.0, now), Some(10.0), "90 days");
        write(tmp.path(), &b, Some(11.0), now).unwrap();
        let text = std::fs::read_to_string(tmp.path().join(FILE)).unwrap();
        assert!(!text.contains("/v/a.mkv"), "dropped: {text}");
    }

    /// A file that does not read is no place: read gives none, the next write starts it again.
    #[test]
    fn a_torn_file_reads_as_none_and_is_written_again() {
        let tmp = tempfile::tempdir().unwrap();
        let now = SystemTime::UNIX_EPOCH + NOW;
        std::fs::write(tmp.path().join(FILE), "[{\"host\":").unwrap();
        let a = key("/v/a.mkv", 1, 1);
        assert_eq!(read(tmp.path(), &a, 60.0, now), None);
        write(tmp.path(), &a, Some(9.0), now).unwrap();
        assert_eq!(read(tmp.path(), &a, 60.0, now), Some(9.0));
    }

    #[test]
    fn clock_words() {
        assert_eq!(clock(754.9), "12:34");
        assert_eq!(clock(5.0), "0:05");
        assert_eq!(clock(3723.0), "1:02:03");
    }
}
