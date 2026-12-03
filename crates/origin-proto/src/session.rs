//! B's side of a `sopen B` session as both sides lay it out (16 §3–§4): the variables BOOT sets,
//! the run folders and the socket names in them, the client's folder and its launcher, the places
//! a real sopen is looked for, and the sentences B prints.

use std::path::{Path, PathBuf};

/// The session's socket on B, set by BOOT (16 §3.6).
pub const SOCK_ENV: &str = "SOPEN_ORIGIN_SOCK";

/// The session's label (A's short host name), set by BOOT; outside a session it picks among
/// sessions with different labels (16 §4).
pub const LABEL_ENV: &str = "SOPEN_ORIGIN";

/// Set by a launcher when it execs the client, removed before any real sopen is exec'd (16 §4).
pub const HOP_ENV: &str = "SOPEN_REMOTE_HOP";

/// The client's folder under B's home: `<sha12>/sopen` the client, `bin/sopen` its launcher
/// (16 §3.4). Nothing under it is ever a real sopen.
pub const REMOTE_DIR: &str = ".local/share/sopen/remote";

/// The line every launcher carries (16 §3.2), so neither a launcher nor the client ever takes one
/// for a real sopen.
pub const LAUNCHER_MARKER: &str = "# sopen-remote launcher";

/// A socket's whole path on B fits in this many bytes (16 §3.3).
pub const SOCKET_PATH_MAX: usize = 100;

/// `no sopen ssh session reaches this host` (16 §4), exit 1.
pub const NO_SESSION: &str = "no sopen ssh session reaches this host";

/// The tmux hint, said once per shell when the session was found by the scan in tmux (16 §4).
pub const TMUX_HINT: &str = "in tmux, `tmux set -ga update-environment SOPEN_ORIGIN_SOCK` gives \
     panes started after the next attach this session's socket";

/// The marker only the app carries (`sopen::remote_clients::APP_MARKER`, a static the app keeps):
/// a file with the client's marker but without this one is a client, never a real sopen (16 §3.2).
/// The client must not carry these bytes in one piece, so they are kept XOR [`APP_MARKER_KEY`]
/// and put together at run time, the key hidden from the optimiser.
pub fn app_marker() -> Vec<u8> {
    let key = std::hint::black_box(APP_MARKER_KEY);
    APP_MARKER_XOR.iter().map(|b| b ^ key).collect()
}

const APP_MARKER_KEY: u8 = 0xa5;

const APP_MARKER_XOR: [u8; 75] = [
    0xd6, 0xca, 0xd5, 0xc0, 0xcb, 0x88, 0xc4, 0xd5, 0xd5, 0x9f, 0x85, 0xd1, 0xcd, 0xc0, 0x85, 0xd6,
    0xca, 0xd5, 0xc0, 0xcb, 0x85, 0xc4, 0xd5, 0xd5, 0xc9, 0xcc, 0xc6, 0xc4, 0xd1, 0xcc, 0xca, 0xcb,
    0x85, 0xcc, 0xd1, 0xd6, 0xc0, 0xc9, 0xc3, 0x89, 0x85, 0xc4, 0x85, 0xd7, 0xc0, 0xc4, 0xc9, 0x85,
    0xd6, 0xca, 0xd5, 0xc0, 0xcb, 0x85, 0xd1, 0xca, 0x85, 0xcc, 0xd1, 0xd6, 0x85, 0xd7, 0xc0, 0xc8,
    0xca, 0xd1, 0xc0, 0x85, 0xc6, 0xc9, 0xcc, 0xc0, 0xcb, 0xd1, 0xd6,
];

/// The client's marker (`sopen_remote::real::CLIENT_MARKER`, which every client build holds in
/// one piece), put together at run time for the app: the app must hold those bytes only inside
/// the clients it embeds — its publish counts them, four (16 §5) — so they are kept XOR
/// [`APP_MARKER_KEY`], the key hidden from the optimiser, as [`app_marker`]'s are.
pub fn client_marker() -> Vec<u8> {
    let key = std::hint::black_box(APP_MARKER_KEY);
    CLIENT_MARKER_XOR.iter().map(|b| b ^ key).collect()
}

const CLIENT_MARKER_XOR: [u8; 73] = [
    0xd6, 0xca, 0xd5, 0xc0, 0xcb, 0x88, 0xd7, 0xc0, 0xc8, 0xca, 0xd1, 0xc0, 0x9f, 0x85, 0xd1, 0xcd,
    0xc0, 0x85, 0xd6, 0xca, 0xd5, 0xc0, 0xcb, 0x85, 0xc6, 0xc9, 0xcc, 0xc0, 0xcb, 0xd1, 0x85, 0xca,
    0xc3, 0x85, 0xc4, 0x85, 0xc5, 0xd6, 0xca, 0xd5, 0xc0, 0xcb, 0x85, 0xe7, 0xc5, 0x85, 0xd6, 0xc0,
    0xd6, 0xd6, 0xcc, 0xca, 0xcb, 0x89, 0x85, 0xcb, 0xc0, 0xd3, 0xc0, 0xd7, 0x85, 0xc4, 0x85, 0xd7,
    0xc0, 0xc4, 0xc9, 0x85, 0xd6, 0xca, 0xd5, 0xc0, 0xcb,
];

/// The session's socket name for `id`: 16 lowercase hex digits and `.sock`.
pub fn socket_name(id: u64) -> String {
    format!("{id:016x}.sock")
}

/// `name` is a session socket's: `^[0-9a-f]{16}\.sock$`.
pub fn is_socket_name(name: &str) -> bool {
    name.strip_suffix(".sock").is_some_and(|hex| {
        hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The run folders, in A's order of choice (16 §3.3): `$XDG_RUNTIME_DIR/sopen`, `~/.sopen/run`,
/// `/tmp/sopen-<uid>` — a relative or empty `XDG_RUNTIME_DIR` or home is left out.
pub fn run_dirs(xdg_runtime_dir: Option<&Path>, home: Option<&Path>, uid: u32) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(runtime) = xdg_runtime_dir.filter(|dir| dir.is_absolute()) {
        dirs.push(runtime.join("sopen"));
    }
    if let Some(home) = home.filter(|dir| dir.is_absolute()) {
        dirs.push(home.join(".sopen/run"));
    }
    dirs.push(PathBuf::from(format!("/tmp/sopen-{uid}")));
    dirs
}

/// A socket of [`socket_name`] in `dir` fits [`SOCKET_PATH_MAX`].
pub fn socket_fits(dir: &Path) -> bool {
    dir.join(socket_name(0)).as_os_str().len() <= SOCKET_PATH_MAX
}

/// The launcher that execs the client at `client` (an absolute path on B): `#!/bin/sh`, then
/// [`LAUNCHER_MARKER`], then `SOPEN_REMOTE_HOP=1` exported and the client exec'd with every
/// argument.
pub fn launcher_script(client: &str) -> String {
    format!(
        "#!/bin/sh\n{LAUNCHER_MARKER}\nSOPEN_REMOTE_HOP=1\nexport SOPEN_REMOTE_HOP\nexec {} \"$@\"\n",
        sh_quote(client)
    )
}

/// One `sh` word that reads back as `word`: single quotes, a `'` written `'\''` (the launcher is
/// `#!/bin/sh`, never fish, so `forward::quote`'s `\` rule is not needed).
fn sh_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// Where a real sopen is looked for after `PATH` — `forward.rs`'s `INSTALL_PATHS`, the Homebrew
/// and cargo folders `--target` looks in — `home`'s two left out without one.
pub fn install_candidates(home: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = [
        "/opt/homebrew/bin/sopen",
        "/usr/local/bin/sopen",
        "/home/linuxbrew/.linuxbrew/bin/sopen",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(home) = home {
        candidates.push(home.join(".linuxbrew/bin/sopen"));
        candidates.push(home.join(".cargo/bin/sopen"));
    }
    candidates
}

/// `this sopen opens only this machine's files (on <label>)` (16 §4), exit 2.
pub fn only_this_machine(label: &str) -> String {
    format!("this sopen opens only this machine's files (on {label})")
}

/// The target that means the session (16 §4: `--target origin`, `SOPEN_TARGET=origin`, the
/// config's `target = "origin"`) — reserved: a host really named so is `user@origin`.
pub const ORIGIN: &str = "origin";

/// A real sopen's refusal of an address or `host:path` the session cannot carry (16 §4): the
/// client's sentence, and `--here` as the way to do it on B. Exit 2.
pub fn only_this_machine_here(label: &str) -> String {
    format!(
        "{} — sopen --here opens it on this machine",
        only_this_machine(label)
    )
}

/// A real sopen's refusal of `--app` through the session (16 §4, §7: B makes A open only its
/// files, in sopen's own windows). Exit 2.
pub fn no_app_through(label: &str) -> String {
    format!(
        "--app does not go through the session to {label}, which opens only files in sopen's own \
         windows — sopen --here --app opens it on this machine"
    )
}

/// A real sopen's refusal when `SOPEN_ORIGIN_SOCK`'s socket is there but does not answer `hello`
/// (16 §4: only a refused connect, or no socket at all, means the session is gone): the open goes
/// nowhere else. `label` is the session's (`SOPEN_ORIGIN`), when set. Exit 1.
pub fn not_answering(label: Option<&str>) -> String {
    let session = match label {
        Some(label) => format!("the sopen ssh session to {label}"),
        None => "this sopen ssh session".to_string(),
    };
    format!("{session} is not answering — try again, or use --here to open it on this machine")
}

/// What a real sopen adds to its refusal of a file that is not there yet inside a session (16
/// §4: the session carries only B's files that exist; `--here` makes a new one on B).
pub const NEW_FILE_HERE: &str = "sopen --here opens a new file on this machine";

/// `origin:path` (16 §4, §7: opening A's files from B is deferred). Exit 2.
pub const ORIGIN_NOT_A_SOURCE: &str = "origin:path is not a source — origin is the machine of \
     the sopen ssh session (--target origin); a host named origin is user@origin or another alias";

/// `sopen --tui`'s switch (F12) with `origin` as its destination (16 §4, 10 T11: the switch skips
/// the session, whose protocol carries only opens of files).
pub const ORIGIN_NO_SWITCH: &str = "the switch does not go to origin: the sopen ssh session \
     opens only files there — --here switches on this machine";

/// The refusal when sessions from more than one machine answer (16 §4), naming them.
pub fn several_origins(labels: &[String]) -> String {
    format!(
        "sopen ssh sessions from several machines reach this host ({}) — {LABEL_ENV}=<label> picks one",
        labels.join(", ")
    )
}
