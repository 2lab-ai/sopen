//! What sopen on A and the sopen client on B say to each other in a `sopen B` session
//! (`.prd/16-sopen-ssh.md` §6, §7) — one copy, used by both sides: A's handler reads a request
//! with [`read_line`] and [`parse_request`] and writes an [`Answer`]; B's client builds its
//! [`Request`] with [`Request::to_line`], which refuses what A would refuse, and reads A's answers
//! with [`parse_hello`] and [`parse_open_answer`]. [`session`] holds B's side of the layout both
//! sides agree on: the variables, the run folders and socket names, the client's folder, the
//! launcher and the sentences B prints. [`client`] is B's side of an open — finding the session
//! and sending the open — which both sopens on B run: the client and B's real sopen (SS-real).
//!
//! The protocol is one JSON line each way: `{"v":1,"op":"hello"}` → `{"label":…,"started":…}`;
//! `{"v":1,"op":"open","paths":[…],"flags":[…]}` → `{"started":true}` or `{"ok":false,"msg":…}`,
//! then `{"ended":<code>}`; `{"v":1,"op":"address","scheme":…,"host":…,"port":…,"path":…}` — an
//! address on B's own loopback, [`address`]'s one copy of what goes through — answered as an
//! `open` is. A request is at most [`MAX_REQUEST`] bytes, which wins over the counts of
//! [`MAX_PATHS`] and [`MAX_PATH_BYTES`].

pub mod address;
pub mod client;
mod json;
mod message;
mod path;
pub mod session;

pub use address::{Address, AddressProblem, Scheme};
pub use message::{
    ended_code, ended_line, exit_code, parse_hello, parse_open_answer, parse_request, read_line,
    Answer, Flags, Line, Refusal, Request, VERSION,
};
pub use path::{check_label, check_path, is_bidi_control, PathProblem};

use std::time::Duration;

/// A request's line, its `\n` not counted (16 §6: a request ≤ 8 KiB, which wins over §7's counts).
pub const MAX_REQUEST: usize = 8 * 1024;

/// Paths in one `open` (16 §7).
pub const MAX_PATHS: usize = 16;

/// One path's length in bytes (16 §7).
pub const MAX_PATH_BYTES: usize = 4096;

/// The rate limits A's handler enforces (16 §7) — data here, enforced by SS-wrap: children alive
/// at once for one session (an `address` is one child, as one file is).
pub const MAX_CHILDREN: usize = 4;

/// Opens A starts in any minute for one session (16 §7).
pub const MAX_OPENS_PER_MINUTE: usize = 30;

/// How long A waits for a request's line after B connects (16 §7).
pub const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(2);

/// How long B's scan waits for each socket's `hello` answer, connect included (16 §4).
pub const SCAN_HELLO_TIMEOUT: Duration = Duration::from_millis(200);

/// How long B gives A to take an open — the connect, the request and A's first answer
/// (`started` or a refusal) together; A's handler (SS-wrap) must answer within it, its SFTP stat
/// of the paths included. After `started` B's wait for `ended` has no bound (16 §4: B stays while
/// A's window is open).
pub const OPEN_ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(test)]
mod tests;
