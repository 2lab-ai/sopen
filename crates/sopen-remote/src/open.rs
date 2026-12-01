//! A plain open answered by the client (16 §4): each path resolved on B, one `open`, connected
//! until A's `ended`. What the protocol cannot carry is refused here before A is asked anything
//! — A checks again whatever B sent.

use crate::args::is_foreign;
use crate::discover::{self, Found};
use crate::{print, say, Context};
use origin_proto::session;
use origin_proto::{
    ended_line, exit_code, is_bidi_control, parse_open_answer, read_line, Answer, Flags, Line,
    PathProblem, Refusal, Request, MAX_PATHS, MAX_REQUEST,
};
use std::ffi::OsString;
use std::io::{BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;

/// Opens `paths` on A; the exit code.
pub fn open(ctx: &Context, paths: &[OsString], flags: Flags) -> u8 {
    // `host:path` or an address: this sopen opens only this machine's files, said with the label.
    if paths
        .iter()
        .any(|path| path.to_str().is_some_and(is_foreign))
    {
        return match discover::discover(ctx) {
            Ok(found) => {
                discover::hint(ctx, &found);
                say(&session::only_this_machine(&found.label));
                2
            }
            Err(missing) => {
                say(&missing.to_string());
                1
            }
        };
    }
    if paths.len() > MAX_PATHS {
        say(&Refusal::TooManyPaths.to_string());
        return 1;
    }
    let mut resolved = Vec::with_capacity(paths.len());
    for (i, path) in paths.iter().enumerate() {
        let real = match std::fs::canonicalize(path) {
            Ok(real) => real,
            Err(e) => {
                say(&format!("{}: {e}", Path::new(path).display()));
                return 1;
            }
        };
        match real.into_os_string().into_string() {
            Ok(real) => resolved.push(real),
            Err(_) => {
                say(&Refusal::Path(i, PathProblem::NotUtf8).to_string());
                return 1;
            }
        }
    }
    let request = Request::Open {
        paths: resolved,
        flags,
    };
    let line = match request.to_line() {
        Ok(line) => line,
        Err(refusal) => {
            say(&refusal.to_string());
            return 1;
        }
    };
    let found = match discover::discover(ctx) {
        Ok(found) => found,
        Err(missing) => {
            say(&missing.to_string());
            return 1;
        }
    };
    discover::hint(ctx, &found);
    ask(&found, &line)
}

/// Sends `line` and stays until A's `ended`. Ctrl+C here ends this process with the default
/// signal disposition: the connection closes, and A's window stays (11 §7 "The end").
fn ask(found: &Found, line: &str) -> u8 {
    let label = &found.label;
    let stream = match UnixStream::connect(&found.socket) {
        Ok(stream) => stream,
        Err(e) => {
            say(&format!("cannot reach the session to {label}: {e}"));
            return 1;
        }
    };
    if let Err(e) = (&stream).write_all(line.as_bytes()) {
        say(&format!("cannot reach the session to {label}: {e}"));
        return 1;
    }
    let mut reader = BufReader::new(&stream);
    let mut started = false;
    loop {
        let answer = match read_line(&mut reader, MAX_REQUEST) {
            Ok(Line::Line(answer)) => parse_open_answer(&answer),
            Ok(Line::TooLong) => None,
            Ok(Line::End) | Err(_) => {
                say(&if started {
                    format!("the session to {label} ended before sopen there did")
                } else {
                    format!("the session to {label} closed before it answered")
                });
                return 1;
            }
        };
        match answer {
            Some(Answer::Started) => started = true,
            Some(Answer::Refused(msg)) => {
                say(&printable(&msg));
                return 1;
            }
            Some(Answer::Ended(code)) => {
                let text = ended_line(label, code);
                if code == 0 {
                    print(&text);
                } else {
                    say(&text);
                }
                return exit_code(code);
            }
            Some(Answer::Hello { .. }) | None => {
                say(&format!("{label} answered what this sopen does not read"));
                return 1;
            }
        }
    }
}

/// A's sentence as B's terminal shows it: a control or bidi character becomes U+FFFD.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || is_bidi_control(c) {
                char::REPLACEMENT_CHARACTER
            } else {
                c
            }
        })
        .collect()
}
