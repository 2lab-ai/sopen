//! The sopen client on B (`.prd/16-sopen-ssh.md` §4): what `sopen` is inside a `sopen B`
//! session, and what B's launchers start outside one.
//!
//! - `sopen [--hex|--gui] PATH…` ([`args`]): each path resolved on B (`realpath`), one `open`
//!   to A through the session's socket ([`discover`], [`open`]), connected until A's `ended`;
//!   `opened on <label>` or the fixed sentence, A's code as the exit code. An `http(s)://`
//!   address on B's own loopback, alone: one `address` to A, which shows it in sopen's address
//!   window through a tunnel over the session (`opened <address> on <label>`). `host:path` or
//!   another address: refused, exit 2.
//! - `--target origin` is answered here, in a session or not; never handed on.
//! - Anything else — `--here`, another `--target`, a subcommand — is handed to B's real sopen
//!   ([`real`], 16 §3.2's rule), else refused: this sopen only opens.
//! - Outside a session (no `SOPEN_ORIGIN_SOCK`) everything goes to B's real sopen when there is
//!   one; only without one does a plain open look for a session.
//!
//! Finding the session and sending the open are `origin_proto::client`'s, the one copy B's real
//! sopen (SS-real) runs too; this crate adds the command line ([`args`]) and the real sopen
//! ([`real`]).

pub mod args;
pub mod real;

pub use origin_proto::client::{discover, open};
pub use origin_proto::client::{print, printable, say, Context, TEST_ROOT_ENV};

use std::ffi::OsString;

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

#[cfg(test)]
mod tests;
