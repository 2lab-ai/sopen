//! [`write_stub`], the one way the tests write a stand-in program. `src/testutil.rs` has it as a
//! module; `tests/cli.rs`, which has no `testutil`, includes this file by its path.

use std::path::Path;
use std::process::Command;

/// Writes `contents` to `path` as an executable (0755): a stand-in program a test is about to
/// start. The test process never holds a write descriptor on `path`. On Linux a file open for
/// writing anywhere cannot be started (ETXTBSY, "Text file busy"), and a child another test thread
/// forks keeps a copy of every descriptor open at that moment until it execs — so a stub written
/// here with `fs::write` could be busy for a moment after it was closed. The bytes go to a
/// temporary file of their own, closed at once, and a child, `install -m 755`, copies them to
/// `path` as a new file (whatever was there is replaced, never written into): once this returns
/// the stub starts at once, with no warm-up and no retry.
pub fn write_stub(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) {
    use std::io::Write as _;
    let path = path.as_ref();
    let mut staged = tempfile::NamedTempFile::new().unwrap();
    staged.write_all(contents.as_ref()).unwrap();
    // Closed here; only its path is kept, removed when it drops.
    let staged = staged.into_temp_path();
    let out = Command::new("install")
        .arg("-m")
        .arg("755")
        .arg(&staged)
        .arg(path)
        .output()
        .unwrap_or_else(|e| panic!("cannot run install for {}: {e}", path.display()));
    assert!(
        out.status.success(),
        "install {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}
