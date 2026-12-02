//! Text editors (spec §3 A2) for text that does not open xtools's own editor (`.prd/12-editor.md`
//! §11: input or output not a terminal), also the file browser's F4 on a folder and Shift+F4 on
//! anything (spec §3a): VS Code first, then Zed. Locate the CLI, build its arguments, spawn it
//! detached. When neither is present, text falls back to `$VISUAL` / `$EDITOR` in the terminal —
//! refused where that would run sopen again ([`refuse_sopen`]).

use anyhow::{bail, Context, Result};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAC_APP_CLI: &str = "/Applications/Zed.app/Contents/MacOS/cli";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }
}

/// Names searched on PATH, in order, then fixed locations (macOS app bundle CLI).
pub fn candidates(os: Os) -> (&'static [&'static str], &'static [&'static str]) {
    match os {
        Os::MacOs => (&["zed"], &[MAC_APP_CLI]),
        Os::Linux => (&["zeditor", "zed"], &[]),
    }
}

/// The Zed CLI, or `None`. `SOPEN_ZED` overrides the search (an empty value = "no Zed").
pub fn locate() -> Option<PathBuf> {
    if let Some(forced) = std::env::var_os("SOPEN_ZED") {
        return (!forced.is_empty()).then(|| PathBuf::from(forced));
    }
    locate_in(Os::current(), std::env::var_os("PATH").as_deref(), |p| {
        is_executable(p)
    })
}

pub fn locate_in(
    os: Os,
    path_var: Option<&OsStr>,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let (names, fixed) = candidates(os);
    for name in names {
        for dir in path_var.map(std::env::split_paths).into_iter().flatten() {
            let candidate = dir.join(name);
            if exists(&candidate) {
                return Some(candidate);
            }
        }
    }
    fixed.iter().map(PathBuf::from).find(|p| exists(p))
}

/// The VS Code CLI, or `None`. `SOPEN_CODE` overrides the search (an empty value = "no VS Code").
pub fn locate_code() -> Option<PathBuf> {
    if let Some(forced) = std::env::var_os("SOPEN_CODE") {
        return (!forced.is_empty()).then(|| PathBuf::from(forced));
    }
    locate_code_in(
        Os::current(),
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
        is_executable,
    )
}

fn locate_code_in(
    os: Os,
    path_var: Option<&OsStr>,
    home: Option<&OsStr>,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    for dir in path_var.map(std::env::split_paths).into_iter().flatten() {
        let candidate = dir.join("code");
        if exists(&candidate) {
            return Some(candidate);
        }
    }
    if os == Os::MacOs {
        let bundle = "Visual Studio Code.app/Contents/Resources/app/bin/code";
        let system = Path::new("/Applications").join(bundle);
        if exists(&system) {
            return Some(system);
        }
        if let Some(home) = home {
            let user = Path::new(home).join("Applications").join(bundle);
            if exists(&user) {
                return Some(user);
            }
        }
    }
    None
}

/// The editor a text file opens in (and the file browser's F4, for a folder or a file).
#[derive(Debug, PartialEq, Eq)]
pub enum Editor {
    Code(PathBuf),
    /// `code_cannot_remote`: VS Code is installed but has no Remote - SSH for this remote path.
    Zed {
        cli: PathBuf,
        code_cannot_remote: bool,
    },
    Neither {
        code_cannot_remote: bool,
    },
}

/// VS Code when found (a remote path also needs its Remote - SSH extension), else Zed.
pub fn choose(
    remote: bool,
    code: Option<PathBuf>,
    remote_ssh: impl FnOnce() -> bool,
    zed: impl FnOnce() -> Option<PathBuf>,
) -> Editor {
    let code_cannot_remote = match code {
        Some(code) if !remote || remote_ssh() => return Editor::Code(code),
        Some(_) => true,
        None => false,
    };
    match zed() {
        Some(cli) => Editor::Zed {
            cli,
            code_cannot_remote,
        },
        None => Editor::Neither { code_cannot_remote },
    }
}

/// Opens `abs` — a folder when `is_dir` — in `editor` and returns the editor's name. `remote` is
/// the `(user, host)` of a remote path. `Neither` is an error that says what was not found
/// (the terminal editor is the CLI's own fallback, never this one's).
pub fn launch(
    editor: &Editor,
    remote: Option<(Option<&str>, &str)>,
    abs: &str,
    is_dir: bool,
) -> Result<&'static str> {
    crate::origin::refuse_hand_off("an editor outside sopen")?;
    match editor {
        Editor::Code(code) => {
            open_args(code, &code_args(remote, abs, is_dir))?;
            Ok("VS Code")
        }
        Editor::Zed { cli, .. } => {
            let arg = match remote {
                Some((user, host)) => remote_url(user, host, abs),
                None => abs.to_string(),
            };
            open(cli, arg.as_ref())?;
            Ok("Zed")
        }
        Editor::Neither { code_cannot_remote } => {
            let no_code = if *code_cannot_remote {
                "VS Code has no Remote - SSH extension"
            } else {
                "VS Code was not found"
            };
            bail!("{no_code} and Zed was not found; install an editor")
        }
    }
}

/// Whether Remote - SSH is in VS Code's extensions directory: `$VSCODE_EXTENSIONS` when set (VS
/// Code's own override, also the test hook), else `~/.vscode/extensions`. Read from disk, without
/// starting VS Code.
pub fn remote_ssh_installed() -> bool {
    extensions_dir(
        std::env::var_os("VSCODE_EXTENSIONS"),
        std::env::var_os("HOME"),
    )
    .is_some_and(|dir| remote_ssh_in(&dir))
}

/// `$VSCODE_EXTENSIONS` when non-empty, else `$HOME/.vscode/extensions`.
fn extensions_dir(var: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    match var.filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => home.map(|h| Path::new(&h).join(".vscode").join("extensions")),
    }
}

/// Whether `dir` (a VS Code extensions directory) holds Remote - SSH: a directory
/// `ms-vscode-remote.remote-ssh-<version>` that is not a key of `.obsolete` (a JSON object of
/// uninstalled, not yet removed directories). `remote-ssh-edit-<version>` is a different extension.
pub fn remote_ssh_in(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let obsolete: serde_json::Map<String, serde_json::Value> = std::fs::read(dir.join(".obsolete"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return false;
        };
        let is_remote_ssh = name
            .to_ascii_lowercase()
            .strip_prefix("ms-vscode-remote.remote-ssh-")
            .is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()));
        is_remote_ssh && entry.path().is_dir() && !obsolete.contains_key(name)
    })
}

/// `code` arguments. A local path is passed as it is (VS Code stats it). A remote one is a
/// `vscode-remote://ssh-remote+[user@]host/<path>` URI behind `--folder-uri` or `--file-uri`:
/// `--remote` with a bare path would make VS Code guess the kind from the name (a dot = file).
/// VS Code percent-decodes the URI path, so it is encoded the way [`remote_url`] encodes it.
pub fn code_args(remote: Option<(Option<&str>, &str)>, path: &str, is_dir: bool) -> Vec<OsString> {
    let Some((user, host)) = remote else {
        return vec![OsString::from(path)];
    };
    let user = user.map(|u| format!("{u}@")).unwrap_or_default();
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let flag = if is_dir { "--folder-uri" } else { "--file-uri" };
    let uri = format!(
        "vscode-remote://ssh-remote+{user}{host}{}",
        encode_path(&path)
    );
    vec![OsString::from(flag), OsString::from(uri)]
}

pub(crate) fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// `ssh://[user@]host/abs/path` (IPv6 hosts bracketed). `abs_path` comes from SFTP realpath.
/// Zed percent-decodes the path, so it is percent-encoded here: a literal `%41` would otherwise
/// open `A`, `#` and `?` would start a fragment or query, and a URL parser drops trailing spaces
/// and tabs.
pub fn remote_url(user: Option<&str>, host: &str, abs_path: &str) -> String {
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let user = user.map(|u| format!("{u}@")).unwrap_or_default();
    let path = if abs_path.starts_with('/') {
        abs_path.to_string()
    } else {
        format!("/{abs_path}")
    };
    format!("ssh://{user}{host}{}", encode_path(&path))
}

/// RFC 3986 path characters stay (unreserved, sub-delims, `:`, `@`, `/`); every other byte of
/// the UTF-8 path becomes `%XX`.
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for &b in path.as_bytes() {
        let keep = b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/".contains(&b);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Spawns `zed <arg>` in its own process group with no stdio, so it outlives sopen and the
/// terminal's Ctrl-C. Waits briefly ([`editor_wait`]): the CLI hands off to the app and exits;
/// a quick non-zero exit is reported. Returns the command line that was run (for the debug log
/// and receipts).
pub fn open(zed: &Path, arg: &OsStr) -> Result<String> {
    open_args(zed, &[arg.to_os_string()])
}

/// Spawns an editor with argv-only arguments, without shell interpolation.
pub fn open_args(editor: &Path, args: &[OsString]) -> Result<String> {
    use std::os::unix::process::CommandExt;
    let line = crate::render_command(editor.as_os_str(), args);
    crate::debug!("spawn: {line}");
    let mut child = Command::new(editor)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .with_context(|| format!("cannot start {}", editor.display()))?;
    let deadline = Instant::now() + editor_wait(std::env::var_os("SOPEN_EDITOR_WAIT").as_deref());
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                bail!("{} exited with {status}", editor.display());
            }
            return Ok(line);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(line)
}

/// The longest `SOPEN_EDITOR_WAIT` may make the wait for an editor CLI's quick exit.
const EDITOR_WAIT_MAX_S: f64 = 120.0;

/// How long [`open_args`] waits for the editor CLI's quick exit (it returns as soon as the CLI
/// exits): `SOPEN_EDITOR_WAIT=<seconds>` (tests: a loaded machine can take longer than the
/// usual 3 s to start a stand-in and see it fail), at most [`EDITOR_WAIT_MAX_S`]; anything else
/// — not a positive number — the usual 3 s. Never unbounded: an editor that never exits never
/// holds sopen.
fn editor_wait(value: Option<&OsStr>) -> Duration {
    value
        .and_then(OsStr::to_str)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .map(|s| Duration::from_secs_f64(s.min(EDITOR_WAIT_MAX_S)))
        .unwrap_or(Duration::from_secs(3))
}

/// `$VISUAL`, then `$EDITOR`, then `vi`.
pub fn terminal_editor() -> OsString {
    terminal_editor_named().1
}

/// [`terminal_editor`] and the variable it came from (`None`: the `vi` it falls back to).
fn terminal_editor_named() -> (Option<&'static str>, OsString) {
    ["VISUAL", "EDITOR"]
        .into_iter()
        .find_map(|name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(|v| (Some(name), v))
        })
        .unwrap_or_else(|| (None, OsString::from("vi")))
}

/// Whether the terminal editor `editor` — a `$VISUAL` / `$EDITOR` value, its arguments and all —
/// is sopen itself: its first word's file name is `sopen`, or that word resolves to `me` (this
/// sopen, `std::env::current_exe`): a path as it is, a bare name looked up on `path` as `sh`
/// looks it up, both followed through their links.
pub fn names_sopen(editor: &OsStr, me: Option<&Path>, path: Option<&OsStr>) -> bool {
    let text = editor.to_string_lossy();
    let Some(first) = text.split_whitespace().next() else {
        return false;
    };
    // A quoted first word, as `sh` reads it.
    let first = first.trim_matches(['"', '\'']);
    if Path::new(first)
        .file_name()
        .is_some_and(|name| name == "sopen")
    {
        return true;
    }
    let Some(me) = me.and_then(|me| std::fs::canonicalize(me).ok()) else {
        return false;
    };
    let found = match first.contains('/') {
        true => Some(PathBuf::from(first)),
        false => path
            .into_iter()
            .flat_map(std::env::split_paths)
            .map(|dir| dir.join(first))
            .find(|candidate| is_executable(candidate)),
    };
    found
        .and_then(|found| std::fs::canonicalize(found).ok())
        .is_some_and(|found| found == me)
}

/// Set in the environment of the terminal editor sopen runs ([`run_terminal_editor`]): how many
/// terminal editors of sopens deep it is, that editor's value and the file it is given
/// ([`terminal_editor_marker`]). A sopen that would run the same editor on the same file under it
/// is the same run again — `EDITOR=sopen` reached through `env`, a wrapper script, a quoted path
/// or a link — and its fallback is refused ([`refuse_sopen`]); so is a sopen [`MAX_DEPTH`] deep,
/// whatever it edits (a cycle over two files, or two editors). A shell or a sopen under that
/// editor that edits another file, or picks another editor, at a lesser depth runs. Never
/// forwarded to a HOST.
pub const IN_TERMINAL_EDITOR: &str = "SOPEN_IN_TERMINAL_EDITOR";

/// The depth of terminal editors ([`IN_TERMINAL_EDITOR`]) at which a sopen's own fallback to one
/// is refused: one inside four, each started by a sopen.
pub const MAX_DEPTH: u32 = 4;

/// [`IN_TERMINAL_EDITOR`]'s value for the terminal editor `depth` deep, `editor` (the `$VISUAL` /
/// `$EDITOR` value, arguments and all) run on `path` (followed through its links where it
/// exists): `<depth>:<editor>:<path>`, the depth in decimal and the other two as hex, so any bytes
/// go through.
pub fn terminal_editor_marker(depth: u32, editor: &OsStr, path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let path = canonical(path);
    format!(
        "{depth}:{}:{}",
        hex(editor.as_bytes()),
        hex(path.as_os_str().as_bytes())
    )
}

/// `path` followed through its links, where it exists; else as given.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// What a [`terminal_editor_marker`] value says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Marker {
    depth: u32,
    editor: OsString,
    path: PathBuf,
}

/// The [`Marker`] a [`terminal_editor_marker`] value names; `None` for any value it does not make
/// (a stale or foreign one, a depth that is not a number, empty halves, a byte that is not hex).
fn read_marker(value: &OsStr) -> Option<Marker> {
    use std::os::unix::ffi::OsStringExt as _;
    let unhex = |s: &str| -> Option<Vec<u8>> {
        if s.is_empty() || !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
            .collect()
    };
    let mut parts = value.to_str()?.split(':');
    let (depth, editor, path) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || depth.is_empty() || !depth.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Marker {
        depth: depth.parse().ok()?,
        editor: OsString::from_vec(unhex(editor)?),
        path: PathBuf::from(OsString::from_vec(unhex(path)?)),
    })
}

/// How many terminal editors of sopens deep the marker `value` says this sopen is: 0 for none,
/// and for one that does not read.
fn depth_of(value: Option<&OsStr>) -> u32 {
    value.and_then(read_marker).map_or(0, |m| m.depth)
}

/// Why running `editor` on `would_pass` under the marker `value` is refused, if it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Again {
    /// The same editor on the same file as the run the marker names.
    Loop,
    /// This many terminal editors deep: [`MAX_DEPTH`] or more.
    Deep(u32),
}

/// [`Again`] for running `editor` on `would_pass` (`None`: not known yet, a remote file's copy)
/// under the marker `value`; `None` when that is no loop. A marker that does not read is none.
fn again(value: Option<&OsStr>, editor: &OsStr, would_pass: Option<&Path>) -> Option<Again> {
    let marker = value.and_then(read_marker)?;
    let same = |path: &Path| marker.editor == editor && marker.path == canonical(path);
    if would_pass.is_some_and(same) {
        return Some(Again::Loop);
    }
    (marker.depth >= MAX_DEPTH).then_some(Again::Deep(marker.depth))
}

/// Refuses the terminal editor on `shown` where it would take this same route again — a run
/// that opens no xtools editor (no terminal, or a hook that keeps it windowless) and no VS Code
/// or Zed that can open it — and again, each sopen waiting for the next: when `$VISUAL` /
/// `$EDITOR` is sopen itself ([`names_sopen`], the clearer line), when this sopen runs under the
/// terminal editor another sopen started with the same editor on the same file, `would_pass`
/// (`None` where that file is not known yet: a remote one's copy, which [`run_terminal_editor`]
/// checks), and when it is [`MAX_DEPTH`] such editors deep ([`IN_TERMINAL_EDITOR`]).
pub fn refuse_sopen(shown: &str, would_pass: Option<&Path>) -> Result<()> {
    let (var, editor) = terminal_editor_named();
    if let Some(var) = var {
        let me = std::env::current_exe().ok();
        let path = std::env::var_os("PATH");
        if names_sopen(&editor, me.as_deref(), path.as_deref()) {
            bail!(
                "{var} is sopen, which would only run this again: this run opens no xtools \
                 editor (no terminal, or SOPEN_LIST / SOPEN_AUTOSAVE / SOPEN_AUTOEXPORT) and \
                 neither VS Code nor Zed can open {shown} here — set {var} to another editor"
            );
        }
    }
    let marker = std::env::var_os(IN_TERMINAL_EDITOR);
    match again(marker.as_deref(), &editor, would_pass) {
        None => Ok(()),
        Some(Again::Loop) => bail!(
            "{shown} was not opened: this sopen runs inside the terminal editor another sopen \
             started on this same file, and it would run that same editor ({}) on it again — \
             this run opens no xtools editor and neither VS Code nor Zed can open it here; \
             refused, so that EDITOR=sopen cannot loop: set VISUAL or EDITOR to another editor",
            editor.to_string_lossy()
        ),
        Some(Again::Deep(depth)) => bail!(
            "sopen is {depth} terminal editors deep (each one's sopen ran its terminal editor \
             again), so {shown} was not opened: this run opens no xtools editor and neither VS \
             Code nor Zed can open it here; set VISUAL or EDITOR to another editor"
        ),
    }
}

/// Runs the terminal editor on `file` and waits, [`IN_TERMINAL_EDITOR`] (one deeper than this
/// sopen, this editor, this file) in its environment. The editor value may carry arguments
/// (`code -w`), so it goes through `sh -c '<editor> "$@"'` the way git runs `$EDITOR`. One that
/// would take this route again is refused first ([`refuse_sopen`]).
pub fn run_terminal_editor(file: &Path) -> Result<()> {
    crate::origin::refuse_hand_off("an editor outside sopen")?;
    refuse_sopen(&file.display().to_string(), Some(file))?;
    let editor = terminal_editor();
    let depth = depth_of(std::env::var_os(IN_TERMINAL_EDITOR).as_deref()).saturating_add(1);
    let mut script = editor.clone();
    script.push(" \"$@\"");
    let status = Command::new("sh")
        .arg("-c")
        .arg(&script)
        .arg(&editor)
        .arg(file)
        .env(
            IN_TERMINAL_EDITOR,
            terminal_editor_marker(depth, &editor, file),
        )
        .status()
        .with_context(|| format!("cannot run {}", editor.to_string_lossy()))?;
    if !status.success() {
        bail!("{} exited with {status}", editor.to_string_lossy());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 §11, ED-route: a `$VISUAL` / `$EDITOR` that is sopen itself — by its first word's file
    /// name, or by what that word resolves to (a path, a link, a name on PATH) — is refused, so
    /// `EDITOR=sopen` with no terminal and no VS Code or Zed never runs sopen again; any other
    /// editor, arguments and all, runs. The real recursion is never run: this is the choice alone.
    #[test]
    fn the_terminal_editor_that_is_sopen_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap();
        let me = dir.join("build").join("sopen-test-binary");
        std::fs::create_dir(dir.join("build")).unwrap();
        // Never run: stand-ins for this sopen and another editor, executable as PATH needs.
        crate::testutil::write_stub(&me, "#!/bin/sh\nexit 1\n");
        let bin = dir.join("bin");
        std::fs::create_dir(&bin).unwrap();
        // `ed2` on PATH is a link to this sopen; `vim` there is another program.
        std::os::unix::fs::symlink(&me, bin.join("ed2")).unwrap();
        crate::testutil::write_stub(bin.join("vim"), "#!/bin/sh\nexit 1\n");
        let link = dir.join("my-editor");
        std::os::unix::fs::symlink(&me, &link).unwrap();
        let path = std::env::join_paths([dir.join("empty"), bin.clone()]).unwrap();
        let is = |editor: &str| names_sopen(OsStr::new(editor), Some(&me), Some(&path));
        // By name, wherever it is and whatever follows it.
        for editor in [
            "sopen",
            "sopen --tui --here",
            "/opt/homebrew/bin/sopen",
            "  ./sopen --here",
            "\"/usr/local/bin/sopen\" --tui",
        ] {
            assert!(is(editor), "{editor:?}");
        }
        // By what it resolves to: this binary itself, a link to it, a name on PATH linked to it.
        let shown = me.display().to_string();
        for editor in [shown.as_str(), link.to_str().unwrap(), "ed2", "ed2 -w"] {
            assert!(is(editor), "{editor:?}");
        }
        // Any other editor runs.
        for editor in [
            "vim",
            "vim -u NONE",
            "code -w",
            "nano",
            "sopen-wrapper",
            "",
            "  ",
        ] {
            assert!(!is(editor), "{editor:?}");
        }
        // With no sopen to compare with, only the name decides.
        assert!(!names_sopen(OsStr::new("ed2"), None, Some(&path)));
        assert!(names_sopen(OsStr::new("sopen -w"), None, None));
        // The re-entry marker names its depth, the editor and the file, any bytes in either; a
        // loop is the same editor on the same file (through a link too), nothing else.
        use std::os::unix::ffi::OsStrExt as _;
        let odd = OsStr::from_bytes(b"ed \xff:\n x");
        let marker = terminal_editor_marker(1, odd, &me);
        assert_eq!(
            read_marker(OsStr::new(&marker)),
            Some(Marker {
                depth: 1,
                editor: odd.to_os_string(),
                path: me.clone()
            })
        );
        let m = Some(OsStr::new(&marker));
        assert_eq!(again(m, odd, Some(&me)), Some(Again::Loop));
        assert_eq!(
            again(m, odd, Some(&link)),
            Some(Again::Loop),
            "through a link"
        );
        assert_eq!(again(m, odd, Some(&bin.join("vim"))), None, "another file");
        assert_eq!(
            again(m, OsStr::new("vi"), Some(&me)),
            None,
            "another editor"
        );
        assert_eq!(again(m, odd, None), None, "the file not known yet");
        for junk in [
            "",
            "4242",
            "zz:zz",
            "6869:2f",
            "1:6869:",
            "1::2f",
            "1:6:2f",
            "1:+f:2f",
            "+1:69:2f",
            "x:69:2f",
            ":69:2f",
            "1:69:2f:2f",
            "99999999999:69:2f",
        ] {
            let junk = Some(OsStr::new(junk));
            assert_eq!(
                (again(junk, odd, Some(&me)), depth_of(junk)),
                (None, 0),
                "{junk:?}"
            );
        }
        assert_eq!((again(None, odd, Some(&me)), depth_of(None)), (None, 0));
        // The depth cap: 3 deep runs whatever it edits, 4 deep (and more) is refused; the depth
        // reads back as written.
        let deep = |depth: u32| terminal_editor_marker(depth, OsStr::new("vi"), &me);
        for (depth, want) in [
            (3, None),
            (4, Some(Again::Deep(4))),
            (9, Some(Again::Deep(9))),
        ] {
            let marker = deep(depth);
            let m = Some(OsStr::new(&marker));
            assert_eq!(depth_of(m), depth);
            assert_eq!(again(m, odd, Some(&bin.join("vim"))), want, "{depth}");
        }
        // The same editor on the same file at depth 4: the loop's own line first.
        let marker = terminal_editor_marker(4, odd, &me);
        assert_eq!(
            again(Some(OsStr::new(&marker)), odd, Some(&me)),
            Some(Again::Loop)
        );
    }

    /// `SOPEN_EDITOR_WAIT` is seconds, capped at 120; anything else is the usual 3 s — never
    /// "until it exits".
    #[test]
    fn the_editor_wait_is_seconds_and_bounded() {
        let wait = |v: &str| editor_wait(Some(OsStr::new(v)));
        assert_eq!(editor_wait(None), Duration::from_secs(3));
        assert_eq!(wait("60"), Duration::from_secs(60));
        assert_eq!(wait(" 0.5 "), Duration::from_millis(500));
        assert_eq!(wait("100000"), Duration::from_secs(120));
        for other in ["exit", "", "0", "-5", "inf", "NaN", "3s"] {
            assert_eq!(wait(other), Duration::from_secs(3), "{other:?}");
        }
    }

    #[test]
    fn code_discovery_and_arguments() {
        let path = std::env::join_paths(["/a", "/b"]).unwrap();
        let bundle = "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code";
        let user = "/home/test/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code";
        assert_eq!(
            locate_code_in(
                Os::MacOs,
                Some(&path),
                Some(OsStr::new("/home/test")),
                |p| p == Path::new("/b/code") || p == Path::new(bundle)
            ),
            Some(PathBuf::from("/b/code"))
        );
        assert_eq!(
            locate_code_in(Os::MacOs, None, Some(OsStr::new("/home/test")), |p| p
                == Path::new(bundle)),
            Some(PathBuf::from(bundle))
        );
        assert_eq!(
            locate_code_in(Os::MacOs, None, Some(OsStr::new("/home/test")), |p| p
                == Path::new(user)),
            Some(PathBuf::from(user))
        );
        assert_eq!(
            locate_code_in(Os::Linux, None, Some(OsStr::new("/home/test")), |p| p
                == Path::new(user)),
            None
        );
        // A local path is passed as it is: VS Code stats it.
        for path in ["/folder # % 한글", "/folder # % 한글/file $(touch x).txt"] {
            assert_eq!(code_args(None, path, true), [OsString::from(path)]);
            assert_eq!(code_args(None, path, false), [OsString::from(path)]);
        }
    }

    #[test]
    fn remote_code_args_name_the_kind() {
        let os = OsString::from;
        let remote = Some((Some("user"), "alias"));
        // A bare `--remote` path's kind is guessed from its name (a dot = file); the URI flags
        // say it: a folder named like a file, a file without an extension.
        assert_eq!(
            code_args(remote, "/srv/proj.v2", true),
            [
                os("--folder-uri"),
                os("vscode-remote://ssh-remote+user@alias/srv/proj.v2")
            ]
        );
        assert_eq!(
            code_args(Some((None, "alias")), "/srv/Makefile", false),
            [
                os("--file-uri"),
                os("vscode-remote://ssh-remote+alias/srv/Makefile")
            ]
        );
        // VS Code percent-decodes the URI path: space, `#`, `?`, `%` and UTF-8 are encoded.
        assert_eq!(
            code_args(remote, "/t/my dir #1 100%41 한글", true),
            [
                os("--folder-uri"),
                os("vscode-remote://ssh-remote+user@alias/t/my%20dir%20%231%20100%2541%20%ED%95%9C%EA%B8%80")
            ]
        );
        assert_eq!(
            code_args(remote, "/t/a?.txt", false),
            [
                os("--file-uri"),
                os("vscode-remote://ssh-remote+user@alias/t/a%3F.txt")
            ]
        );
    }

    #[test]
    fn extensions_dir_falls_back_when_unset_or_empty() {
        let home = || Some(OsString::from("/home/u"));
        let default = Some(PathBuf::from("/home/u/.vscode/extensions"));
        assert_eq!(
            extensions_dir(Some(OsString::from("/x/ext")), home()),
            Some(PathBuf::from("/x/ext"))
        );
        assert_eq!(extensions_dir(Some(OsString::new()), home()), default);
        assert_eq!(extensions_dir(None, home()), default);
        assert_eq!(extensions_dir(None, None), None);
    }

    #[test]
    fn remote_without_remote_ssh_falls_back_to_zed() {
        let code = || Some(PathBuf::from("/bin/code"));
        let zed = || Some(PathBuf::from("/bin/zed"));
        assert_eq!(
            choose(true, code(), || true, zed),
            Editor::Code(PathBuf::from("/bin/code"))
        );
        assert_eq!(
            choose(true, code(), || false, zed),
            Editor::Zed {
                cli: PathBuf::from("/bin/zed"),
                code_cannot_remote: true
            }
        );
        assert_eq!(
            choose(true, code(), || false, || None),
            Editor::Neither {
                code_cannot_remote: true
            }
        );
        // A local path never needs the extension (and does not look for it).
        let unused = || -> bool { panic!("extensions read for a local path") };
        assert_eq!(
            choose(false, code(), unused, zed),
            Editor::Code(PathBuf::from("/bin/code"))
        );
        assert_eq!(
            choose(true, None, || true, zed),
            Editor::Zed {
                cli: PathBuf::from("/bin/zed"),
                code_cannot_remote: false
            }
        );
        assert_eq!(
            choose(false, None, || true, || None),
            Editor::Neither {
                code_cannot_remote: false
            }
        );
    }

    #[test]
    fn remote_ssh_extension_detection() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(!remote_ssh_in(&dir.join("missing")));
        assert!(!remote_ssh_in(dir));
        // Remote - SSH: Editing Configuration Files shares the prefix; it is not Remote - SSH.
        std::fs::create_dir(dir.join("ms-vscode-remote.remote-ssh-edit-0.87.0")).unwrap();
        assert!(!remote_ssh_in(dir));
        std::fs::create_dir(dir.join("ms-vscode-remote.remote-ssh-0.120.0")).unwrap();
        assert!(remote_ssh_in(dir));
        // Uninstalled but not yet removed: VS Code lists it in `.obsolete`.
        std::fs::write(
            dir.join(".obsolete"),
            r#"{"ms-vscode-remote.remote-ssh-0.120.0":true}"#,
        )
        .unwrap();
        assert!(!remote_ssh_in(dir));
        // Only `.obsolete`'s keys count, not a value that happens to spell the name.
        std::fs::write(
            dir.join(".obsolete"),
            r#"{"other":"ms-vscode-remote.remote-ssh-0.120.0"}"#,
        )
        .unwrap();
        assert!(remote_ssh_in(dir));
        // An unreadable `.obsolete` marks nothing obsolete.
        std::fs::write(dir.join(".obsolete"), "not json").unwrap();
        assert!(remote_ssh_in(dir));
    }

    #[test]
    fn urls() {
        assert_eq!(remote_url(None, "box", "/srv/app"), "ssh://box/srv/app");
        assert_eq!(
            remote_url(Some("me"), "box", "/home/me/a.rs"),
            "ssh://me@box/home/me/a.rs"
        );
        assert_eq!(remote_url(None, "::1", "/tmp/x"), "ssh://[::1]/tmp/x");
        assert_eq!(remote_url(None, "box", "rel"), "ssh://box/rel");
    }

    #[test]
    fn url_paths_are_percent_encoded() {
        let cases = [
            ("/t/issue#12.md", "ssh://box/t/issue%2312.md"),
            ("/t/a?.txt", "ssh://box/t/a%3F.txt"),
            ("/t/100%41.txt", "ssh://box/t/100%2541.txt"),
            ("/t/my notes .txt", "ssh://box/t/my%20notes%20.txt"),
            ("/t/한글.md", "ssh://box/t/%ED%95%9C%EA%B8%80.md"),
            ("/t/tab\there", "ssh://box/t/tab%09here"),
            (
                "/srv/a-b_c.d~e/(x)+y=z,@:'!$&*;",
                "ssh://box/srv/a-b_c.d~e/(x)+y=z,@:'!$&*;",
            ),
        ];
        for (path, want) in cases {
            assert_eq!(remote_url(None, "box", path), want, "{path}");
        }
    }

    #[test]
    fn locate_order() {
        let path = std::env::join_paths(["/a", "/b"]).unwrap();
        let only = |hit: &'static str| move |p: &Path| p == Path::new(hit);
        assert_eq!(
            locate_in(Os::MacOs, Some(&path), only("/b/zed")),
            Some(PathBuf::from("/b/zed"))
        );
        assert_eq!(
            locate_in(Os::MacOs, Some(&path), only(MAC_APP_CLI)),
            Some(PathBuf::from(MAC_APP_CLI))
        );
        assert_eq!(locate_in(Os::MacOs, None, only("/a/zed")), None);
        // Linux prefers `zeditor` anywhere on PATH over `zed`.
        let both = |p: &Path| p == Path::new("/a/zed") || p == Path::new("/b/zeditor");
        assert_eq!(
            locate_in(Os::Linux, Some(&path), both),
            Some(PathBuf::from("/b/zeditor"))
        );
        assert_eq!(locate_in(Os::Linux, Some(&path), only(MAC_APP_CLI)), None);
    }
}
