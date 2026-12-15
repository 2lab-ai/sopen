//! `sopen B` / `sopen ssh B` (`.prd/16-sopen-ssh.md`), A's side: the login to B on sopen's own
//! ControlMaster, inside which B's `sopen <file>` opens on A.
//!
//! - [`route`]: when `sopen B` is the login (16 §2).
//! - [`login`]: the steps on the master — `ssh -G`, the probe ([`probe`]), the run folder and
//!   the install ([`install`]), A's listener and the forward, the session with BOOT, the end
//!   (16 §3).
//! - [`handler`]: what A answers B and the child it starts for an open or an address (16 §6,
//!   §7).
//! - The child's own mode, `--from-origin` ([`begin_from_origin`]): B's files through the
//!   session's master only, xtools's windows only — no hand-off off sopen, no git, no F-key
//!   switch — and the title `[from <B>] ` (16 §6). With [`ADDRESS_FLAG`] it shows an address on
//!   B's loopback instead, through [`tunnel`] (16 §6.1).

pub mod handler;
pub mod install;
pub mod login;
pub mod probe;
pub mod route;
pub mod tunnel;

/// The child's flag for an address on B's loopback (16 §6.1, hidden): `--here --from-origin
/// <B> --address`, the address in [`ADDRESS_ENV`].
pub const ADDRESS_FLAG: &str = "--address";

/// The variable that hands the address child its address (16 §6.1): the environment, which
/// only this machine's user (and root) can read — never the command line, which `ps` shows
/// every user (a `?token=`).
pub const ADDRESS_ENV: &str = "SOPEN_ORIGIN_ADDRESS";

use anyhow::{bail, Result};
use std::os::fd::AsFd as _;
use std::path::PathBuf;
use std::sync::OnceLock;

/// A random 64-bit number: `/dev/urandom`, else std's per-process random hasher keys.
pub fn random_u64() -> u64 {
    use std::io::Read as _;
    let mut bytes = [0u8; 8];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok()
    {
        return u64::from_ne_bytes(bytes);
    }
    use std::hash::BuildHasher;
    std::collections::hash_map::RandomState::new().hash_one(std::time::SystemTime::now())
}

/// `--from-origin <B>`'s destination, for the rest of the process.
static FROM_ORIGIN: OnceLock<String> = OnceLock::new();

/// `--from-origin <dest>` (16 §6): this process opens B's file for a `sopen B` session. From now
/// on every ssh it runs for `dest` goes through the session's master at `control` and nothing
/// else (`remote::master_only`), it hands nothing off sopen ([`refuse_hand_off`]), runs no git
/// and no F-key switch, and its titles start `[from <dest>] ` ([`title`]). It goes to A's home
/// (the handler's spawn sets no working folder).
pub fn begin_from_origin(dest: &str, control: Option<PathBuf>) -> Result<()> {
    crate::forward::check_host(dest).map_err(|why| anyhow::anyhow!("--from-origin: {why}"))?;
    let Some(control) = control.filter(|c| c.is_absolute()) else {
        bail!(
            "--from-origin needs the session's control path in {}",
            handler::CONTROL_ENV
        );
    };
    if FROM_ORIGIN.set(dest.to_string()).is_err() {
        bail!("--from-origin is already set");
    }
    crate::remote::master_only(dest, control)?;
    // The handler's log is this run's standard output: held while it lives.
    if let Ok(out) = std::io::stdout().as_fd().try_clone_to_owned() {
        hold_log(std::fs::File::from(out));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        let _ = std::env::set_current_dir(home);
    }
    Ok(())
}

/// The log a `--from-origin` child writes, locked until the process ends (16 §6: the handler's
/// sweep passes over a log a live child holds). Only a regular file; `true` once held.
pub fn hold_log(file: std::fs::File) -> bool {
    static HELD: OnceLock<crate::cache::Locked> = OnceLock::new();
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    match crate::cache::Locked::try_take(file) {
        Ok(Some(locked)) => HELD.set(locked).is_ok(),
        _ => false,
    }
}

/// The destination of a `--from-origin` run, if this is one.
pub fn from_origin() -> Option<&'static str> {
    FROM_ORIGIN.get().map(String::as_str)
}

/// `text` as a terminal or a title may show it: every control (C0, DEL, C1) and bidi control as
/// U+FFFD.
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

/// A window's title: in a `--from-origin` run, `[from <B>] ` first, and every control (C0, C1)
/// or bidi control in what follows — B's file name and path among it — as U+FFFD (16 §6, §6.1).
pub fn title(title: &str) -> String {
    match from_origin() {
        Some(dest) => from_title(dest, title),
        None => title.to_string(),
    }
}

/// [`title`] for B `dest`.
pub fn from_title(dest: &str, title: &str) -> String {
    format!("[from {}] {}", printable(dest), printable(title))
}

/// `Err` in a `--from-origin` run: `what` (an editor, an app, the system browser) would take B's
/// file off sopen (16 §6, §6.1).
pub fn refuse_hand_off(what: &str) -> Result<()> {
    match from_origin() {
        Some(dest) => bail!("{what} is not offered for a file opened from {dest}"),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 §6.1's title: the prefix first; controls and bidi controls in what B chose become U+FFFD.
    #[test]
    fn the_title_starts_with_where_it_came_from() {
        assert_eq!(
            from_title("box", "box:/home/me/a\u{202e}gnp.exe\u{1b}[2J\u{85}"),
            "[from box] box:/home/me/a\u{fffd}gnp.exe\u{fffd}[2J\u{fffd}"
        );
        assert_eq!(from_title("me@box", "x"), "[from me@box] x");
        // Not a `--from-origin` run (the tests never are): unchanged.
        assert_eq!(title("box:/a"), "box:/a");
        assert!(refuse_hand_off("VS Code").is_ok());
    }
}
