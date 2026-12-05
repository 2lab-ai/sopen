//! The screen (10 §8 "A remote screen", T12; X7-screen): whether the screen `sopen --tui` is
//! looked at on is this machine's or another's — what X7-video reads (a local screen plays a
//! video; a remote one shows its first frame and `F12 plays it in the window`, with no sound, T22).
//!
//! - **What it is** ([`pick`]), read once a run, at start, before the terminal is taken
//!   ([`of_process`]): `SOPEN_SCREEN` (`local` or `remote`; empty is unset, any other word an
//!   error), else the config's `screen` (the file read only then, an error only where `screen`'s
//!   own value is wrong: [`crate::config::screen_at`]), else remote where `SSH_CONNECTION` is set,
//!   else where `SSH_TTY` is (empty is unset), else local. The owner's herdr path — a TUI on this
//!   machine whose pane is looked at from another — has no ssh variable: `screen = "remote"` is
//!   the owner's setting there.
//! - **Where it is said** ([`InForce::line`]): F1's help in the terminal, the line after the
//!   pictures'; and the status row at start, once a run, until the next key or click — but in a
//!   receipt run (`SOPEN_CELLS`), which reads no key, whose status row stays the window's.
//! - **Where it is kept** ([`set`], [`of`]): in the terminal's egui context while the backend holds
//!   the terminal, so a window's pass in the terminal (X7-video's media window) reads it from its
//!   `ui`'s context, as half blocks are read ([`super::pictures::blocks::of`]); a window's own
//!   context has none: a window has no screen.

use crate::config::Screen;
use anyhow::{bail, Result};
use eframe::egui;

/// Where the screen in force came from (the help's words, [`InForce::line`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    /// `SOPEN_SCREEN`.
    Variable,
    /// The config's `screen`.
    Config,
    /// `SSH_CONNECTION` is set.
    SshConnection,
    /// `SSH_TTY` is set, `SSH_CONNECTION` not.
    SshTty,
    /// None of them.
    Nothing,
}

/// The screen in force and where it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InForce {
    pub screen: Screen,
    pub from: From,
}

impl InForce {
    /// Whether it is another machine's screen: no sound plays to it, no video at the protocol's
    /// rate (T8, T22).
    #[cfg_attr(not(test), allow(dead_code))] // X7-video reads it; only the tests until then.
    pub fn remote(&self) -> bool {
        self.screen == Screen::Remote
    }

    /// The help's line and the status row's at start: `screen: remote (SSH_CONNECTION)`,
    /// `screen: local (no SSH_CONNECTION, SSH_TTY)`, `screen: remote (SOPEN_SCREEN)`.
    pub fn line(&self) -> String {
        let from = match self.from {
            From::Variable => "SOPEN_SCREEN",
            From::Config => "the config's screen",
            From::SshConnection => "SSH_CONNECTION",
            From::SshTty => "SSH_TTY",
            From::Nothing => "no SSH_CONNECTION, SSH_TTY",
        };
        format!("screen: {} ({from})", self.screen.word())
    }
}

/// The screen in force (10 §8, T12): `variable`, `SOPEN_SCREEN`'s value (empty is unset; a word
/// other than `local` or `remote` is an error); else the config's `screen` (`config`, read only
/// then); else remote where `ssh_connection` (`SSH_CONNECTION`'s value), then `ssh_tty`
/// (`SSH_TTY`'s), is set and not empty; else local.
pub(crate) fn pick(
    variable: Option<&str>,
    config: impl FnOnce() -> Result<Option<Screen>>,
    ssh_connection: Option<&str>,
    ssh_tty: Option<&str>,
) -> Result<InForce> {
    if let Some(word) = variable.filter(|v| !v.is_empty()) {
        let Some(screen) = Screen::of_word(word) else {
            bail!("SOPEN_SCREEN must be local or remote (got '{word}')");
        };
        let from = From::Variable;
        return Ok(InForce { screen, from });
    }
    if let Some(screen) = config()? {
        let from = From::Config;
        return Ok(InForce { screen, from });
    }
    let set = |v: Option<&str>| v.is_some_and(|v| !v.is_empty());
    let (screen, from) = match () {
        _ if set(ssh_connection) => (Screen::Remote, From::SshConnection),
        _ if set(ssh_tty) => (Screen::Remote, From::SshTty),
        _ => (Screen::Local, From::Nothing),
    };
    Ok(InForce { screen, from })
}

/// This process's screen ([`pick`]): its environment and its config file (none where it has no
/// path). A run reads it once, at start; a test's backend has none, so where a test runs does not
/// change it.
pub(crate) fn of_process() -> Result<InForce> {
    let var = |key: &str| std::env::var_os(key).map(|v| v.to_string_lossy().into_owned());
    let config = || match crate::config::path() {
        Ok(path) => crate::config::screen_at(&path),
        Err(_) => Ok(None),
    };
    let (variable, connection, tty) = (var("SOPEN_SCREEN"), var("SSH_CONNECTION"), var("SSH_TTY"));
    pick(
        variable.as_deref(),
        config,
        connection.as_deref(),
        tty.as_deref(),
    )
}

/// The screen kept in a terminal's context ([`set`]).
#[derive(Clone, Default)]
struct Kept(Option<InForce>);

fn id() -> egui::Id {
    egui::Id::unique("sopen-term-screen")
}

/// Says that `ctx`'s passes are shown on `screen` (the backend, while it holds the terminal), or
/// on none (`None`: it let the terminal go).
pub(crate) fn set(ctx: &egui::Context, screen: Option<InForce>) {
    ctx.data_mut(|d| match screen {
        Some(_) => {
            d.insert_temp(id(), Kept(screen));
        }
        None => {
            d.remove_temp::<Kept>(id());
        }
    });
}

/// The screen `ctx`'s passes are shown on: a terminal's, none in a window.
#[cfg_attr(not(test), allow(dead_code))] // X7-video reads it; only the tests until then.
pub(crate) fn of(ctx: &egui::Context) -> Option<InForce> {
    ctx.data(|d| d.get_temp::<Kept>(id()))
        .and_then(|Kept(screen)| screen)
}
