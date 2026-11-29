//! ED-progress's worker without a window: the connection a job runs on passes on what a file
//! layer answers itself — so a local Save through it is the guarded exchange (E32), never a
//! plain rename — a Save's result through the job is the Save's, and a stop decides once.

use super::*;
use crate::remote::LocalFs;

/// A file `notes.txt` read as the editor reads it, its session, an editor on it with `x` typed
/// at its start, and the folder the file is in (the cache beside it).
struct Rig {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    path: String,
    session: Session,
    editor: Editor,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(tmp.path()).unwrap().join("files");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notes.txt");
    std::fs::write(&path, "plain notes\n").unwrap();
    let path = path.to_str().unwrap().to_string();
    let never = AtomicBool::new(false);
    let utf8 = crate::encoding::Encoding::Utf8;
    let read = file::read_local(&path, utf8, &mut |_, _| {}, &never).unwrap();
    let cache = dir.with_file_name("cache");
    let session = Session::new(&read, None, &cache, crate::journal::disk());
    let mut editor = Editor::open(read.original.clone(), Doubt::of(&read.original, false));
    editor.place(0, false);
    assert_eq!(editor.type_text("x"), None);
    Rig {
        _tmp: tmp,
        dir,
        path,
        session,
        editor,
    }
}

/// A local `Origin` on `path`, as the editor opens one.
fn local_origin(path: &str) -> Origin {
    let meta = std::fs::metadata(path).unwrap();
    let at = crate::remote::stat_of(&meta);
    Origin::new(Box::new(LocalFs::new()), None, None, path.to_string(), at)
}

/// The copy a Save's worker writes is the document byte for byte, saved where the editor is.
#[test]
fn the_copy_is_the_document() {
    let r = rig();
    let copy = copy_of(&r.editor).expect("a copy");
    let bytes = |ed: &Editor| {
        let mut out = Vec::new();
        ed.buffer().write_to(&mut out).unwrap();
        out
    };
    assert_eq!(bytes(&copy), b"xplain notes\n");
    assert_eq!(copy.buffer().is_saved(), r.editor.buffer().is_saved());
    assert_eq!(copy.buffer().generation(), r.editor.buffer().generation());
}

/// A local Save through the job's connection is E32's guarded exchange, as on the window's
/// thread: `Watched` passes on `exchange` and `file_id` (without either the replace would go
/// unguarded), the file holds the edit, the copy is marked saved.
#[test]
fn a_local_save_through_the_job_is_guarded() {
    let mut r = rig();
    let mut origin = local_origin(&r.path);
    let mut copy = copy_of(&r.editor).expect("a copy");
    let ctl = Ctl::default();
    ctl.set_whole(r.session.baseline().size);
    let saved = save(&mut origin, &mut r.session, &mut copy, &ctl, false).unwrap();
    match &saved {
        Saved::Written { unguarded, .. } => assert_eq!(*unguarded, None, "{saved:?}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(std::fs::read(&r.path).unwrap(), b"xplain notes\n");
    assert!(copy.buffer().is_saved(), "the copy marked saved");
    assert!(!ctl.halted());
    // What the connection answers is the file layer's own.
    let mut fs = LocalFs::new();
    let want = fs.file_id(&r.path).unwrap();
    assert!(want.is_some());
    assert_eq!(
        Watched::new(&mut fs, &ctl, false).file_id(&r.path).unwrap(),
        want
    );
    let leftover: Vec<_> = (std::fs::read_dir(&r.dir).unwrap().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".sopen-"))
        .collect();
    assert!(leftover.is_empty(), "{leftover:?}");
}

/// Stopped before its first step, a Save writes nothing and says it ended on the stop; a stop
/// asked for once the replace is decided is refused, and the Save goes to its end.
#[test]
fn a_stop_decides_once() {
    let mut r = rig();
    let mut origin = local_origin(&r.path);
    let mut copy = copy_of(&r.editor).expect("a copy");
    let ctl = Ctl::default();
    assert!(ctl.cancel(), "open: the stop wins");
    let got = save(&mut origin, &mut r.session, &mut copy, &ctl, false);
    assert!(got.is_err() && ctl.halted(), "{got:?}");
    assert_eq!(std::fs::read(&r.path).unwrap(), b"plain notes\n");
    let ctl = Ctl::default();
    assert!(ctl.commit(), "the replace is next");
    assert!(!ctl.cancel(), "a stop after it is refused");
    assert!(!ctl.cancelled() && !ctl.stoppable());
    assert!(ctl
        .line("saving", "it can no longer be stopped", None)
        .ends_with("it can no longer be stopped"));
}

/// The local disk, but a whole read of `target` asks Esc first (`ctl.cancel`): Esc during today's
/// re-read before a local Save's exchange (12 E32).
struct EscAtRead {
    inner: LocalFs,
    ctl: Arc<Ctl>,
    target: String,
}

impl RemoteFs for EscAtRead {
    fn stat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        self.inner.stat_opt(path)
    }
    fn lstat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        self.inner.lstat_opt(path)
    }
    fn realpath(&mut self, path: &str) -> Result<String> {
        self.inner.realpath(path)
    }
    fn read_head(&mut self, path: &str, max: usize) -> Result<Vec<u8>> {
        self.inner.read_head(path, max)
    }
    fn list_dir(&mut self, path: &str) -> Result<Vec<String>> {
        self.inner.list_dir(path)
    }
    fn list_entries(&mut self, path: &str) -> Result<Vec<Entry>> {
        self.inner.list_entries(path)
    }
    fn read_to(
        &mut self,
        path: &str,
        out: &mut dyn std::io::Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        if path == self.target {
            self.ctl.cancel();
        }
        self.inner.read_to(path, out, progress)
    }
    fn create_from(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
    ) -> std::result::Result<Uploaded, CreateError> {
        self.inner.create_from(local, path, like)
    }
    fn create_from_stoppable(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
        stop: &dyn Fn() -> bool,
    ) -> std::result::Result<Uploaded, CreateError> {
        self.inner.create_from_stoppable(local, path, like, stop)
    }
    fn set_mode(&mut self, path: &str, mode: u32) -> Result<()> {
        self.inner.set_mode(path, mode)
    }
    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        self.inner.rename_over(from, to)
    }
    fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
        self.inner.link_new(from, to)
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.inner.remove(path)
    }
    fn exchange(&mut self, a: &str, b: &str) -> Result<()> {
        self.inner.exchange(a, b)
    }
    fn file_id(&mut self, path: &str) -> Result<Option<(FileId, u64)>> {
        self.inner.file_id(path)
    }
    fn sync_dir(&mut self, dir: &str) -> Result<()> {
        self.inner.sync_dir(dir)
    }
    fn move_new(&mut self, from: &str, to: &str) -> Result<()> {
        self.inner.move_new(from, to)
    }
}

/// A local Save (the exchange route, 12 E32) stopped during today's re-read before its exchange:
/// that read is cut short and nothing is replaced — the file as it was, no temp of it beside the
/// file, its staged copy gone from the cache, its record ended (no `save` in the journal).
#[test]
fn a_local_save_stopped_before_its_exchange_changes_nothing() {
    let mut r = rig();
    let ctl = Arc::new(Ctl::default());
    let fs = EscAtRead {
        inner: LocalFs::new(),
        ctl: ctl.clone(),
        target: r.path.clone(),
    };
    let meta = std::fs::metadata(&r.path).unwrap();
    let at = crate::remote::stat_of(&meta);
    let mut origin = Origin::new(Box::new(fs), None, None, r.path.clone(), at);
    let mut copy = copy_of(&r.editor).expect("a copy");
    ctl.set_whole(r.session.baseline().size);
    let got = save(&mut origin, &mut r.session, &mut copy, &ctl, false);
    assert!(got.is_err() && ctl.halted(), "{got:?}");
    assert_eq!(std::fs::read(&r.path).unwrap(), b"plain notes\n");
    let beside: Vec<_> = (std::fs::read_dir(&r.dir).unwrap().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".sopen-"))
        .collect();
    assert!(beside.is_empty(), "{beside:?}");
    let cache = r.dir.with_file_name("cache");
    let mut staged = Vec::new();
    let mut stack = vec![cache.join(".edits")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            match e.file_type().is_ok_and(|t| t.is_dir()) {
                true => stack.push(e.path()),
                false => staged.push(e.path()),
            }
        }
    }
    staged.retain(|p| p.to_string_lossy().contains(".edited-"));
    assert!(staged.is_empty(), "{staged:?}");
    let journal = r.session.journal_dir().expect("the journal").to_path_buf();
    assert!(!journal.join("save").exists(), "its record ended");
    assert!(!copy.buffer().is_saved());
}
