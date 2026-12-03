//! B's side of an open (`.prd/16-sopen-ssh.md` §4), one copy for both sopens that send one: the
//! client a session puts on B (`sopen-remote`) and B's real sopen, which follows the session
//! itself (SS-real).
//!
//! - [`discover`]: the session — `$SOPEN_ORIGIN_SOCK` when it answers `hello`, else the run
//!   folders' sockets (the scan: the client's, and `--target origin`'s; never a real sopen's
//!   plain open), and the tmux hint.
//! - [`open`]: each path resolved on B (`realpath`), one `open` to A, connected until A's
//!   `ended`; `opened on <label>` or the fixed sentence, A's code as the exit code.
//!
//! The scan reads fixed absolute paths (`/tmp/sopen-<uid>`, the Homebrew folders): the tests set
//! [`TEST_ROOT_ENV`] to have them read under a folder of theirs instead, so no test reaches a real
//! sopen or a real session on the machine it runs on. Only a debug build (the tests') reads it;
//! the release builds B gets do not.

pub mod discover;
pub mod open;
mod sys;

use crate::session::{HOP_ENV, LABEL_ENV, SOCK_ENV};
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The test hook that moves the fixed absolute paths under a folder of the test's.
pub const TEST_ROOT_ENV: &str = "SOPEN_REMOTE_TEST_ROOT";

/// What a sopen on B reads from its environment, once, at its start.
#[derive(Debug, Clone)]
pub struct Context {
    /// `SOPEN_ORIGIN_SOCK`, when set and not empty: inside a session.
    pub sock: Option<PathBuf>,
    /// `SOPEN_ORIGIN`, when set and not empty: picks a session by its label.
    pub pick: Option<String>,
    /// `SOPEN_REMOTE_HOP=1`: a launcher started this client.
    pub hop: bool,
    pub home: Option<PathBuf>,
    pub xdg_runtime_dir: Option<PathBuf>,
    pub path: Option<OsString>,
    /// Inside tmux (`TMUX` set): the scan says the tmux hint.
    pub tmux: bool,
    /// `/`, or [`TEST_ROOT_ENV`]'s folder.
    pub root: PathBuf,
    pub uid: u32,
    /// This process's own file (to the client, never a real sopen, whatever it holds).
    pub exe: Option<PathBuf>,
}

impl Context {
    pub fn from_env() -> Context {
        let set = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty());
        Context {
            sock: set(SOCK_ENV).map(PathBuf::from),
            pick: set(LABEL_ENV).and_then(|v| v.into_string().ok()),
            hop: std::env::var_os(HOP_ENV).is_some_and(|v| v == "1"),
            home: set("HOME").map(PathBuf::from),
            xdg_runtime_dir: set("XDG_RUNTIME_DIR").map(PathBuf::from),
            path: set("PATH"),
            tmux: set("TMUX").is_some(),
            // Read by a debug build only (the tests'), never by the release builds B gets.
            root: set(TEST_ROOT_ENV)
                .filter(|_| cfg!(debug_assertions))
                .map_or_else(|| PathBuf::from("/"), PathBuf::from),
            uid: sys::uid(),
            exe: std::env::current_exe().ok(),
        }
    }

    /// `abs`, one of the fixed absolute paths, under [`Context::root`].
    pub fn rooted(&self, abs: &Path) -> PathBuf {
        match abs.strip_prefix("/") {
            Ok(rest) if self.root != Path::new("/") => self.root.join(rest),
            _ => abs.to_path_buf(),
        }
    }

    /// `path` under [`Context::root`] when it is one of `fixed` (the entries of a list that do
    /// not come from `HOME` or `XDG_RUNTIME_DIR`), else as it is.
    pub fn rooted_if_fixed(&self, path: PathBuf, fixed: &[PathBuf]) -> PathBuf {
        if fixed.contains(&path) {
            self.rooted(&path)
        } else {
            path
        }
    }
}

/// `arg` names another machine's file or an address — `host:path` by sopen's own rule
/// (`src/target.rs`'s `colon`: a `:` before any `/`, `[v6]:` bracketed, `./a:b` and `/x:y`
/// local), `http(s)://…` among them.
pub fn is_foreign(arg: &str) -> bool {
    let bytes = arg.as_bytes();
    if bytes.first() == Some(&b':') {
        return false;
    }
    let mut bracket = bytes.first() == Some(&b'[');
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'@' && bytes.get(i + 1) == Some(&b'[') {
            bracket = true;
        }
        if b == b']' && bytes.get(i + 1) == Some(&b':') && bracket {
            return true;
        }
        if b == b':' && !bracket {
            return true;
        }
        if b == b'/' {
            return false;
        }
    }
    false
}

/// `sopen: <line>` on the standard error, [`printable`]; a closed one is not an error.
pub fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "sopen: {}", printable(line));
}

/// `text` as a terminal may show it: a control or bidi character (a file name's ESC, an OSC
/// sequence, BEL; anything A sent) becomes U+FFFD.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || crate::is_bidi_control(c) {
                char::REPLACEMENT_CHARACTER
            } else {
                c
            }
        })
        .collect()
}

/// `line` on the standard output; a closed one is not an error (never `println!`, which would
/// end the run with 101).
pub fn print(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

#[cfg(test)]
mod tests;
