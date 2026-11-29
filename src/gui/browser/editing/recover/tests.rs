//! The listing's wait (ED-recover): a text journal still locked is tried again for a while, as
//! 07 §3 has it; another kind's journal of the same file never holds F4.

use super::*;
use crate::edit::ops::{Doubt, Editor};
use crate::journal::{Journal, Keep, Kind, Seen, Snapshot};
use crate::remote::Fingerprint;
use std::time::UNIX_EPOCH;

/// A file in a folder of its own, and a cache, both real paths.
fn rig() -> (tempfile::TempDir, PathBuf, String) {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let cache = root.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let file = root.join("notes.txt");
    std::fs::write(&file, b"plain notes\n").unwrap();
    (tmp, cache, file.to_str().unwrap().to_string())
}

/// The hex window's journal of `path`, one generation published.
fn hex_journal(cache: &Path, path: &str) -> Journal {
    let mut j = Journal::create(crate::journal::disk(), cache, "local", path, Kind::Hex).unwrap();
    j.publish(&Snapshot {
        baseline: Fingerprint {
            size: 12,
            mtime: UNIX_EPOCH,
            sha256: None,
        },
        seen: Seen::pages([(0, crate::journal::sha256(b"plain notes\n"))]),
        edits: "0x0: 41 was 70\n".to_string(),
        pastes: Vec::new(),
    })
    .unwrap();
    j
}

/// A hex journal of the same file — live (its lock held) or left (free) — is not the editor's:
/// the listing offers nothing and does not wait for it.
#[test]
fn a_hex_journal_beside_it_is_not_waited_for() {
    for live in [true, false] {
        let (_tmp, cache, path) = rig();
        let j = hex_journal(&cache, &path);
        let held = live.then_some(j);
        let t0 = Instant::now();
        let found = rows(&cache, "local", &path, &AtomicBool::new(false));
        let took = t0.elapsed();
        assert!(found.is_empty(), "{live}");
        assert!(
            took < LOCK_RETRY,
            "{live}: waited {took:?} for a hex journal"
        );
        drop(held);
    }
}

/// The positive control: a text journal whose lock is still taken (a session not yet gone) is
/// tried again for the whole while before the listing gives up on it.
#[test]
fn a_text_journal_still_locked_is_waited_for() {
    let (_tmp, cache, path) = rig();
    let never = AtomicBool::new(false);
    let read = file::read_local(
        &path,
        crate::encoding::Encoding::Utf8,
        &mut |_, _| {},
        &never,
    )
    .unwrap();
    let mut ed = Editor::open(read.original.clone(), Doubt::of(&read.original, false));
    let mut session = file::Session::new(&read, None, &cache, crate::journal::disk());
    ed.place(0, false);
    assert_eq!(ed.type_text("A"), None);
    let t0 = Instant::now();
    while session.keep(&ed) == Keep::Keeping {
        assert!(t0.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(session.keep(&ed), Keep::Kept);
    let t0 = Instant::now();
    let found = rows(&cache, "local", &path, &never);
    assert!(found.is_empty(), "a live session's journal is not offered");
    assert!(t0.elapsed() >= LOCK_RETRY, "waited {:?}", t0.elapsed());
    drop(session);
}

/// L3: a remote read that failed makes no connection to find the file's journals — `list`
/// takes none: they are looked for in the local cache by the path the browser names — and finds
/// the host's journal there; the editor's `Origin` connects at Restore's first use.
#[test]
fn a_failed_remote_read_finds_its_journal_with_no_connection() {
    let (_tmp, cache, path) = rig();
    let around = (Some("box".to_string()), cache.clone());
    let never = AtomicBool::new(false);
    let failed: Result<Opened, String> = Err(format!("cannot open {path}"));
    assert!(list(&failed, &path, &around, &never).rows.is_empty());
    let read = file::read_local(
        &path,
        crate::encoding::Encoding::Utf8,
        &mut |_, _| {},
        &never,
    )
    .unwrap();
    {
        let mut ed = Editor::open(read.original.clone(), Doubt::of(&read.original, false));
        let mut session = file::Session::new(&read, Some("box"), &cache, crate::journal::disk());
        ed.place(0, false);
        assert_eq!(ed.type_text("A"), None);
        let t0 = Instant::now();
        while session.keep(&ed) != Keep::Kept {
            assert!(t0.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let listed = list(&failed, &path, &around, &never);
    assert_eq!(listed.rows.len(), 1);
    assert_eq!(listed.target, path);
}

/// A text journal kept, for `path`: the session dropped (gone) unless `live`, which hands it back.
fn journal_of(cache: &Path, path: &str, live: bool) -> Option<file::Session> {
    let never = AtomicBool::new(false);
    let read = file::read_local(
        path,
        crate::encoding::Encoding::Utf8,
        &mut |_, _| {},
        &never,
    )
    .unwrap();
    let mut ed = Editor::open(read.original.clone(), Doubt::of(&read.original, false));
    let mut session = file::Session::new(&read, None, cache, crate::journal::disk());
    ed.place(0, false);
    assert_eq!(ed.type_text("A"), None);
    let t0 = Instant::now();
    while session.keep(&ed) != Keep::Kept {
        assert!(t0.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(2));
    }
    live.then_some(session)
}

/// Item 1: a read cancelled while its journals are listed — here mid-way, the listing waiting
/// on a live session's journal — offers none: the listing comes back empty, its locks let go.
#[test]
fn a_read_cancelled_while_listing_offers_nothing() {
    let (_tmp, cache, path) = rig();
    journal_of(&cache, &path, false);
    let _live = journal_of(&cache, &path, true);
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let late = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        stop.store(true, Ordering::Relaxed);
    });
    let read = file::read_local(
        &path,
        crate::encoding::Encoding::Utf8,
        &mut |_, _| {},
        &never(),
    )
    .unwrap();
    let opened: Result<Opened, String> = Ok(Opened {
        fs: Origin::new(
            Box::new(crate::remote::LocalFs::new()),
            None,
            None,
            path.clone(),
            crate::remote::LocalFs::new().stat(&path).unwrap(),
        ),
        read,
        guessed: false,
    });
    let listed = list(&opened, &path, &(None, cache.clone()), &cancel);
    late.join().unwrap();
    assert!(cancel.load(Ordering::Relaxed), "cancelled mid-way");
    assert!(
        listed.rows.is_empty(),
        "nothing offered to a cancelled read"
    );
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}
