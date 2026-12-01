//! B's real sopen (16 §3.2): an executable `sopen` found the way `--target` finds one — on `PATH`,
//! then `forward.rs`'s Homebrew and cargo folders — that is not one of this feature's own files:
//! not under `~/.local/share/sopen/remote/`, not a launcher (`# sopen-remote launcher` in the
//! head of a `#!` script), and not this client itself. And the hand-off to it.

use crate::Context;
use origin_proto::session::{self, LAUNCHER_MARKER};
use std::ffi::OsString;
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How much of a file's head is read for the launcher's marker. A launcher is a few lines; the
/// app's binary carries the launcher's text deep inside, never in its first bytes.
pub const HEAD: usize = 4096;

/// B's real sopen, if there is one.
pub fn find(ctx: &Context) -> Option<PathBuf> {
    let on_path = ctx
        .path
        .iter()
        .flat_map(std::env::split_paths)
        // `command -v` reads an empty or relative entry as the working folder: never here.
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("sopen"));
    let fixed = session::install_candidates(None);
    let installed = session::install_candidates(ctx.home.as_deref())
        .into_iter()
        .map(|candidate| ctx.rooted_if_fixed(candidate, &fixed));
    on_path
        .chain(installed)
        .find(|candidate| is_executable(candidate) && !is_ours(candidate, ctx))
}

/// A file (through links) with an execute bit, as `[ -f ] && [ -x ]` asks.
fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
}

/// `path` is one of this feature's own files (never a real sopen).
pub fn is_ours(path: &Path, ctx: &Context) -> bool {
    let resolved = std::fs::canonicalize(path).ok();
    if let Some(remote) = ctx.home.as_ref().map(|home| home.join(session::REMOTE_DIR)) {
        let remote_resolved = std::fs::canonicalize(&remote).ok();
        if path.starts_with(&remote)
            || resolved.as_ref().is_some_and(|real| {
                real.starts_with(&remote)
                    || remote_resolved
                        .as_ref()
                        .is_some_and(|root| real.starts_with(root))
            })
        {
            return true;
        }
    }
    if is_launcher(path) {
        return true;
    }
    // This client itself, wherever it was put (not exec'd again: it would only look again).
    let me = ctx.exe.as_ref().and_then(|exe| std::fs::metadata(exe).ok());
    let it = std::fs::metadata(path).ok();
    matches!((me, it), (Some(me), Some(it)) if me.dev() == it.dev() && me.ino() == it.ino())
}

/// `path` is a launcher: a `#!` script with the marker line in its first [`HEAD`] bytes.
pub fn is_launcher(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::with_capacity(HEAD);
    if file.take(HEAD as u64).read_to_end(&mut head).is_err() || !head.starts_with(b"#!") {
        return false;
    }
    head.split(|&b| b == b'\n')
        .any(|line| line.strip_suffix(b"\r").unwrap_or(line) == LAUNCHER_MARKER.as_bytes())
}

/// The second guard (16 §4): a client a launcher started (`SOPEN_REMOTE_HOP=1`) never execs a
/// launcher — checked again on the file about to be exec'd, whatever found it.
pub fn may_exec(real: &Path, hop: bool) -> Result<(), String> {
    if hop && is_launcher(real) {
        return Err(format!(
            "{} is a sopen-remote launcher, and one started this sopen: not starting it again",
            real.display()
        ));
    }
    Ok(())
}

/// Execs `real` with the run's own arguments, `SOPEN_REMOTE_HOP` removed — its own path as its
/// `argv[0]`, as `forward`'s script runs `"$bin"`; returns only when that fails (the exit code).
pub fn hand_off(real: &Path, args: &[OsString], hop: bool) -> u8 {
    if let Err(why) = may_exec(real, hop) {
        crate::say(&why);
        return 1;
    }
    let err = Command::new(real)
        .args(args)
        .env_remove(session::HOP_ENV)
        .exec();
    crate::say(&format!("cannot start {}: {err}", real.display()));
    1
}
