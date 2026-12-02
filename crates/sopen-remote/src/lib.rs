//! The sopen client on B (`.prd/16-sopen-ssh.md` §4): what `sopen` is inside a `sopen B`
//! session, and what B's launchers start outside one.
//!
//! - `sopen [--hex|--gui] PATH…` ([`args`]): each path resolved on B (`realpath`), one `open`
//!   to A through the session's socket ([`discover`], [`open`]), connected until A's `ended`;
//!   `opened on <label>` or the fixed sentence, A's code as the exit code. `host:path` or an
//!   address: refused, exit 2.
//! - `--target origin` is answered here, in a session or not; never handed on.
//! - Anything else — `--here`, another `--target`, a subcommand — is handed to B's real sopen
//!   ([`real`], 16 §3.2's rule), else refused: this sopen only opens.
//! - Outside a session (no `SOPEN_ORIGIN_SOCK`) everything goes to B's real sopen when there is
//!   one; only without one does a plain open look for a session.
//!
//! The scan reads fixed absolute paths (`/tmp/sopen-<uid>`, the Homebrew folders): the tests set
//! `SOPEN_REMOTE_TEST_ROOT=<folder>` to have them read under that folder instead, so no test
//! reaches a real sopen or a real session on the machine it runs on. Only a debug build (the
//! tests') reads it; the release clients B gets do not.

pub mod args;
pub mod discover;
pub mod open;
pub mod real;
mod sys;

use origin_proto::session::{HOP_ENV, LABEL_ENV, SOCK_ENV};
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The test hook that moves the client's fixed absolute paths under a folder of the test's.
pub const TEST_ROOT_ENV: &str = "SOPEN_REMOTE_TEST_ROOT";

/// What the client reads from its environment, once, at its start.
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
    /// This client's own file (never a real sopen, whatever it holds).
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
            // Read by a debug build only (the tests'), never by the release clients B gets.
            root: set(TEST_ROOT_ENV)
                .filter(|_| cfg!(debug_assertions))
                .map_or_else(|| PathBuf::from("/"), PathBuf::from),
            uid: sys::uid(),
            exe: std::env::current_exe().ok(),
        }
    }

    /// `abs`, one of the client's fixed absolute paths, under [`Context::root`].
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

/// The client, with the arguments after `argv[0]`. Returns the exit code, or never returns when
/// it hands the run to a real sopen.
pub fn run(args: &[OsString], ctx: &Context) -> u8 {
    match args::classify(args) {
        args::Command::Usage(why) => {
            say(&why);
            2
        }
        args::Command::HandOff => match real::find(ctx) {
            Some(real) => real::hand_off(&real, args, ctx.hop),
            None => {
                say(args::ONLY_OPENS);
                2
            }
        },
        args::Command::Open {
            paths,
            flags,
            origin,
        } => {
            if !origin && ctx.sock.is_none() {
                if let Some(real) = real::find(ctx) {
                    return real::hand_off(&real, args, ctx.hop);
                }
            }
            open::open(ctx, &paths, flags)
        }
    }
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
            if c.is_control() || origin_proto::is_bidi_control(c) {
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
