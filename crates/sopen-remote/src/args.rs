//! What the command line asks (16 §4): a plain open this client answers, `--target origin`, or
//! something for B's real sopen.

use origin_proto::session::ORIGIN;
use origin_proto::Flags;
use std::ffi::OsString;

/// Said, exit 2, when the client is asked what it does not do and B has no real sopen.
pub const ONLY_OPENS: &str = "this sopen only opens files and addresses on this machine's \
     loopback: sopen [--hex|--gui] PATH…, sopen http://127.0.0.1:PORT/…";

/// The real sopen's subcommands (`main.rs`'s `Cmd`, clap's `help`, and 16 §2's `ssh`): a first
/// positional that is one of them is not a file.
pub const SUBCOMMANDS: [&str; 7] = ["channel", "config", "cut", "help", "ssh", "stems", "update"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `[--hex|--gui] [--target origin] [--] PATH…`; `origin` when `--target origin` was given.
    Open {
        paths: Vec<OsString>,
        flags: Flags,
        origin: bool,
    },
    /// Anything else: for B's real sopen.
    HandOff,
    /// `--target origin` with something this client does not do (it is never handed on): the
    /// sentence, exit 2.
    Usage(String),
}

/// The command `args` (after argv[0]) asks for.
pub fn classify(args: &[OsString]) -> Command {
    let mut flags = Flags::default();
    let (mut origin, mut other, mut after_dashes) = (false, false, false);
    let mut paths = Vec::new();
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let text = match arg.to_str() {
            Some(text) if !after_dashes => text,
            // After `--`, or not UTF-8 (never a flag of sopen's): a path.
            _ => {
                paths.push(arg.clone());
                continue;
            }
        };
        match text {
            "--" => after_dashes = true,
            "--hex" => flags.hex = true,
            "--gui" => flags.gui = true,
            "--target" => match words.next().and_then(|host| host.to_str()) {
                Some(ORIGIN) => origin = true,
                _ => other = true,
            },
            _ if text.starts_with("--target=") => match &text["--target=".len()..] {
                ORIGIN => origin = true,
                _ => other = true,
            },
            "-" => paths.push(arg.clone()),
            _ if text.starts_with('-') => other = true,
            _ if paths.is_empty() && SUBCOMMANDS.contains(&text) => other = true,
            _ => paths.push(arg.clone()),
        }
    }
    if origin && (other || paths.is_empty()) {
        return Command::Usage(
            "with --target origin this sopen takes only [--hex|--gui] PATH…".to_string(),
        );
    }
    if other || paths.is_empty() {
        return Command::HandOff;
    }
    Command::Open {
        paths,
        flags,
        origin,
    }
}

/// `host:path` or an address by sopen's own rule (`origin_proto::client`, which B's real sopen
/// reads them by too).
pub use origin_proto::client::is_foreign;
