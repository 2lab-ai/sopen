//! sopen: open a file or folder on another machine as if it were local. Spec: `.prd/01-spec.md`.
//!
//! Module map: [`target`] parses the scp-style argument and [`url`] a web address (opened in a
//! browser), [`forward`] decides where it opens (here, or on another machine's screen — through an
//! ssh tunnel for a loopback address; [`config`] holds the default), [`remote`] is the file layer
//! (SFTP over the system ssh, or the local disk), [`kind`] routes by type, [`zed`] / [`app`] hand
//! the file to an editor ([`raise`] brings the editor's window to the user on KDE Plasma),
//! [`ffmpeg`] / [`cut`] cut media, [`stems`] splits voice from music, [`cache`] owns local paths,
//! [`usage`] appends the run log, [`fileops`] renames, copies and moves for the file browser,
//! [`stream`] reads a remote file a window shows as a stream, never whole first
//! (`.prd/06-streaming.md`), [`journal`] keeps the windows' unsaved edits on the local disk
//! until they are saved (`.prd/07-streaming-edit.md`), [`git`] reads a repository for the
//! browser's git panel (`.prd/03-git-panel.md`), [`tree`] is the browser's directory tree
//! (F10): its root, the folders that open by themselves, each row's counts and growing size, read
//! through [`remote::treefs`]'s worker — locally behind a watchdog, remotely on a connection of its
//! own (`.prd/05-directory-tree.md`), [`scheme`] is the contract between a page view's web
//! engine and the page server behind its `sopen-page` scheme (`.prd/09-web-view.md` §3.1),
//! [`channel`] reports and switches the release channel and updates sopen through Homebrew
//! (`.prd/01-spec.md` §4b), [`spawn`] starts a child in a session of its own — git's commands,
//! ssh's masters, the remote switch, the F-key watchdog — without a fork of sopen on macOS, and
//! [`remote_clients`] holds the B-side clients a build carries for `sopen B`
//! (`.prd/16-sopen-ssh.md` §5), and [`origin`] is `sopen B` itself on this side: the login on
//! sopen's master, the install, the handler that opens B's files here and the `--from-origin`
//! child's rules.

// Under `sopen --tui` the standard output is the screen: a print there draws over it
// (F-backup-stdout). The standard error is held while the terminal is, so it stays allowed; a
// print a run makes without the terminal held says why at its `allow`. Tests may print.
#![cfg_attr(not(test), deny(clippy::print_stdout))]

pub mod app;
pub mod cache;
pub mod channel;
pub mod config;
pub mod cut;
pub mod edit;
pub mod encoding;
pub mod ffmpeg;
pub mod fileops;
pub mod fnkeys;
pub mod forward;
pub mod git;
pub mod gui;
pub mod journal;
pub mod kind;
pub mod origin;
pub mod raise;
pub mod remote;
pub mod remote_clients;
pub mod scheme;
pub mod spawn;
pub mod stems;
pub mod stream;
pub mod target;
pub mod tree;
pub mod url;
pub mod usage;
pub mod view_keys;
pub mod views;
pub mod zed;

#[cfg(test)]
pub(crate) mod testutil;

/// The build marker: `SOPEN_BUILD_CHANNEL` at compile time — `preview` from preview.yml,
/// `release` from release.yml — or `dev` when it was not set. [`channel`] falls back on it when
/// brew cannot say.
pub fn build_channel() -> &'static str {
    option_env!("SOPEN_BUILD_CHANNEL").unwrap_or("dev")
}

/// `<ver> (<channel> <sha12>)` — `sopen --version` prints `sopen ` before it. Channel and build id
/// come from `SOPEN_BUILD_CHANNEL` / `SOPEN_BUILD_ID` at compile time (`dev` / `unknown` otherwise);
/// the build id is a commit sha, of which the first 12 characters are kept.
pub fn version_text() -> String {
    let channel = build_channel();
    let rev12: String = option_env!("SOPEN_BUILD_ID")
        .unwrap_or("unknown")
        .chars()
        .take(12)
        .collect();
    format!("{} ({channel} {rev12})", env!("CARGO_PKG_VERSION"))
}

/// The credits the windows' two fonts ask for (`assets/fonts/`): JetBrains Mono's (SIL OFL 1.1)
/// and the VGA font's (CC BY-SA 4.0), a line each. They travel with the binary, in `--version`
/// and the long help — a Homebrew install has nothing else.
pub const FONT_CREDIT: &str = "Font: JetBrains Mono NL by The JetBrains Mono Project Authors \
                               (https://github.com/JetBrains/JetBrainsMono), SIL OFL 1.1\n\
                               Font: PxPlus IBM VGA 8x16 by VileR (The Ultimate Oldschool PC \
                               Font Pack, https://int10h.org/oldschool-pc-fonts/), CC BY-SA 4.0";

/// `--version`: the version line, then [`credits`] (`-V` is the version line alone).
pub fn long_version_text() -> String {
    format!("{}\n{}", version_text(), credits())
}

/// The credits that travel with the binary (`--version`, the long help): the fonts', and in a
/// build that separates voice from music the model's, whose authors ask for it
/// ([`stems::CREDIT`]).
pub fn credits() -> String {
    if stems::AVAILABLE {
        format!("{FONT_CREDIT}\n{}", stems::CREDIT)
    } else {
        FONT_CREDIT.to_string()
    }
}

/// A size for people: `999 B`, `1.5 MB` (powers of 1000).
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// True when `SOPEN_LOG=debug`: [`debug!`] lines go to stderr.
pub fn debug_enabled() -> bool {
    std::env::var("SOPEN_LOG").is_ok_and(|v| v.eq_ignore_ascii_case("debug"))
}

/// `debug!("...")` prints `sopen[debug] ...` to stderr when `SOPEN_LOG=debug`, ignoring a write
/// error: a standard error whose reader is gone (a session that died, the F-key watchdog's pipe
/// once sopen has ended) drops the line rather than panicking, as `eprintln!` would.
#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => {
        if $crate::debug_enabled() {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "sopen[debug] {}", format_args!($($arg)*));
        }
    };
}

/// Renders a command line for the debug log: arguments with spaces or quotes are single-quoted.
pub fn render_command(program: &std::ffi::OsStr, args: &[std::ffi::OsString]) -> String {
    let mut out = quote_arg(&program.to_string_lossy());
    for arg in args {
        out.push(' ');
        out.push_str(&quote_arg(&arg.to_string_lossy()));
    }
    out
}

fn quote_arg(arg: &str) -> String {
    let plain = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@+,%[]".contains(c));
    if plain {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{OsStr, OsString};

    #[test]
    fn version_text_shape() {
        let v = version_text();
        assert!(v.starts_with(env!("CARGO_PKG_VERSION")), "{v}");
        assert!(v.ends_with(')'), "{v}");
        assert_eq!(v.matches(' ').count(), 2, "{v}");
    }

    #[test]
    fn render_command_quotes_only_when_needed() {
        let args = [OsString::from("ssh://h/a b"), OsString::from("x")];
        assert_eq!(
            render_command(OsStr::new("/usr/bin/zed"), &args),
            "/usr/bin/zed 'ssh://h/a b' x"
        );
        assert_eq!(quote_arg("it's"), r"'it'\''s'");
    }
}
