//! The probe (16 §3.2): one ssh call that asks B for `uname -s`, `uname -m`, `$HOME`,
//! `$XDG_RUNTIME_DIR`, `id -u`, B's **real sopen**, the login shell's PATH and `$SHELL`, its answers
//! between two marker lines (a login banner — fastfetch, measured — is never read as one).
//!
//! **A real sopen** is an executable `sopen` found the way `--target` finds one (`command -v
//! sopen`, then `forward::INSTALL_PATHS`) that is none of this feature's own files: not under
//! `~/.local/share/sopen/remote/`, not a launcher (a `#!` script holding the marker line in its
//! head), not a build of the client (its marker without the app's; both put together at run
//! time, `origin_proto::session`, so the app never holds the client's in one piece) — the
//! client's own rule (`sopen_remote::real`), in `sh`.

use anyhow::{bail, Context, Result};
use origin_proto::session::{app_marker, client_marker, LAUNCHER_MARKER, REMOTE_DIR};

/// What B said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    /// `uname -s`.
    pub os: String,
    /// `uname -m`.
    pub arch: String,
    /// `$HOME`, absolute.
    pub home: String,
    /// `$XDG_RUNTIME_DIR`, when set.
    pub runtime_dir: Option<String>,
    pub uid: u32,
    /// B's real sopen, if it has one.
    pub real_sopen: Option<String>,
    /// The login shell's `PATH` (`$SHELL -l -c 'printenv PATH'`), as it printed it.
    pub login_path: String,
    /// `$SHELL`, when set: the session's shell (BOOT's fish branch, the first line's hint).
    pub shell: Option<String>,
}

impl Probe {
    /// `dir` (absolute, on B) is an entry of the login shell's PATH.
    pub fn on_login_path(&self, dir: &str) -> bool {
        let dir = dir.trim_end_matches('/');
        self.login_path
            .split(':')
            .any(|entry| entry.trim_end_matches('/') == dir)
    }
}

/// The marker lines around the answers, for a session `id`.
pub fn markers(id: u64) -> (String, String) {
    (
        format!("sopen-probe-{id:016x}-begin"),
        format!("sopen-probe-{id:016x}-end"),
    )
}

/// The probe's `sh` script, on one line (as `forward`'s: no shell reads a newline otherwise).
pub fn script(id: u64) -> String {
    script_with(id, crate::forward::INSTALL_PATHS)
}

/// [`script`] with the install candidates `install_paths` (shell words; tests: a folder of
/// their own, so a sopen installed on the test machine is never read).
fn script_with(id: u64, install_paths: &str) -> String {
    let (begin, end) = markers(id);
    let q = crate::forward::quote;
    // Both markers put together at run time: the app holds the client's only inside the clients
    // it embeds (its publish counts four), and its own once.
    let app = String::from_utf8(app_marker()).expect("the app's marker is text");
    let client = String::from_utf8(client_marker()).expect("the client's marker is text");
    [
        format!("printf '%s\\n' {};", q(&begin)),
        "uname -s; uname -m;".to_string(),
        r#"printf '%s\n' "$HOME" "${XDG_RUNTIME_DIR:-}";"#.to_string(),
        "id -u;".to_string(),
        "real=;".to_string(),
        format!(r#"for c in "$(command -v sopen 2>/dev/null)" {install_paths}; do"#),
        r#"if [ -z "$c" ] || [ ! -f "$c" ] || [ ! -x "$c" ] || [ ! -r "$c" ]; then continue; fi;"#
            .to_string(),
        format!(r#"case $c in "$HOME"/{REMOTE_DIR}/*) continue;; esac;"#),
        format!(
            r#"if [ "$(head -c 2 "$c" 2>/dev/null)" = '#!' ] && head -c 4096 "$c" 2>/dev/null | LC_ALL=C grep -qxF {}; then continue; fi;"#,
            q(LAUNCHER_MARKER)
        ),
        format!(
            r#"if LC_ALL=C grep -qF {} "$c" 2>/dev/null && ! LC_ALL=C grep -qF {} "$c" 2>/dev/null; then continue; fi;"#,
            q(&client),
            q(&app)
        ),
        "real=$c; break;".to_string(),
        "done;".to_string(),
        r#"printf '%s\n' "$real";"#.to_string(),
        // The login shell's PATH: no shell syntax in what it runs (fish's PATH is a list); its
        // last line, past anything its startup printed.
        r#"p=$("${SHELL:-/bin/sh}" -l -c 'printenv PATH' </dev/null 2>/dev/null | tail -n 1);"#
            .to_string(),
        r#"printf '%s\n' "$p" "${SHELL:-}";"#.to_string(),
        format!("printf '%s\\n' {}", q(&end)),
    ]
    .join(" ")
}

/// The words for B's sshd: `exec sh -c <script> sopen-probe`, every word but `exec` quoted.
pub fn words(id: u64) -> Vec<String> {
    let q = crate::forward::quote;
    vec![
        "exec".to_string(),
        q("sh"),
        q("-c"),
        q(&script(id)),
        q("sopen-probe"),
    ]
}

/// B's answers, read between the markers of session `id`.
pub fn parse(stdout: &[u8], id: u64) -> Result<Probe> {
    let (begin, end) = markers(id);
    let text = String::from_utf8_lossy(stdout);
    let mut lines = text.lines().map(|l| l.strip_suffix('\r').unwrap_or(l));
    lines
        .by_ref()
        .find(|l| *l == begin)
        .context("B's probe did not answer")?;
    let mut answers: Vec<&str> = Vec::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line == end {
            closed = true;
            break;
        }
        answers.push(line);
    }
    if !closed {
        bail!("B's probe was cut short (no closing marker)");
    }
    let [os, arch, home, runtime, uid, real, path, shell] = answers.as_slice() else {
        bail!("B's probe answered {} lines, not 8", answers.len());
    };
    if !home.starts_with('/') {
        bail!("B's home is not an absolute path ({home})");
    }
    let uid = uid
        .trim()
        .parse()
        .with_context(|| format!("B's id -u is not a number ({uid})"))?;
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    Ok(Probe {
        os: os.trim().to_string(),
        arch: arch.trim().to_string(),
        home: home.to_string(),
        runtime_dir: some(runtime).filter(|r| r.starts_with('/')),
        uid,
        real_sopen: some(real),
        login_path: path.to_string(),
        shell: some(shell),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_client_marker_is_the_clients() {
        assert_eq!(
            client_marker(),
            sopen_remote_marker(),
            "crates/sopen-remote/src/real.rs CLIENT_MARKER"
        );
    }

    /// The client's marker as its source writes it (the client crate is not a dependency here).
    fn sopen_remote_marker() -> &'static [u8] {
        let source = include_str!("../../crates/sopen-remote/src/real.rs");
        let start = source.find("*b\"").unwrap() + 3;
        let len = source[start..].find('"').unwrap();
        &source.as_bytes()[start..start + len]
    }

    /// A banner before the markers and after them is never read; the seven answers are.
    #[test]
    fn only_the_lines_between_the_markers_are_read() {
        let (b, e) = markers(7);
        let out = format!(
            "fastfetch\n{b}\nLinux\nx86_64\n/home/me\n/run/user/1000\n1000\n\n\
             /home/me/.local/bin:/usr/bin\n/usr/bin/fish\n{e}\nbye\n"
        );
        let probe = parse(out.as_bytes(), 7).unwrap();
        assert_eq!(
            probe,
            Probe {
                os: "Linux".into(),
                arch: "x86_64".into(),
                home: "/home/me".into(),
                runtime_dir: Some("/run/user/1000".into()),
                uid: 1000,
                real_sopen: None,
                login_path: "/home/me/.local/bin:/usr/bin".into(),
                shell: Some("/usr/bin/fish".into()),
            }
        );
        assert!(probe.on_login_path("/home/me/.local/bin"));
        assert!(probe.on_login_path("/home/me/.local/bin/"));
        assert!(!probe.on_login_path("/home/me/.local"));
        // Another session's markers, or none, are no answer.
        assert!(parse(out.as_bytes(), 8).is_err());
        assert!(parse(b"Linux\n", 7).is_err());
        let short = format!("{b}\nLinux\n{e}\n");
        assert!(parse(short.as_bytes(), 7).is_err());
        // The answers without the closing marker (a probe cut short) are no answer.
        let cut = out.split(&e).next().unwrap();
        assert!(parse(cut.as_bytes(), 7).is_err());
    }

    /// The script under `sh`, with a home of its own and a PATH holding `bins`: what it answers
    /// for the real sopen.
    fn real_sopen_in(home: &Path, bins: &Path) -> Option<String> {
        let shell = home.join("login-shell");
        crate::testutil::write_stub(&shell, "#!/bin/sh\necho banner\nexec /bin/sh \"$@\"\n");
        let out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script_with(
                1,
                &home.join("not-installed/sopen").display().to_string(),
            ))
            .arg("sopen-probe")
            .env_clear()
            .env("HOME", home)
            .env("SHELL", &shell)
            .env("PATH", format!("{}:/usr/bin:/bin", bins.display()))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let probe = parse(&out.stdout, 1).unwrap();
        assert_eq!(probe.home, home.to_str().unwrap());
        assert!(probe.login_path.contains(bins.to_str().unwrap()));
        assert_eq!(probe.shell.as_deref(), shell.to_str());
        probe.real_sopen
    }

    /// 16 §3.2: a launcher, the client (anywhere) and anything under the client's folder are
    /// never a real sopen; the app (its marker beside the client's) and an old sopen are.
    #[test]
    fn the_real_sopen_rule_runs_on_b_as_the_client_reads_it() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let bins = tmp.path().join("bin");
        std::fs::create_dir_all(&bins).unwrap();
        std::fs::create_dir_all(home.join(REMOTE_DIR).join("bin")).unwrap();
        let sopen = bins.join("sopen");
        assert_eq!(real_sopen_in(&home, &bins), None);
        crate::testutil::write_stub(&sopen, origin_proto::session::launcher_script("/x/client"));
        assert_eq!(real_sopen_in(&home, &bins), None, "a launcher");
        let mut client = b"\x7fELF...".to_vec();
        client.extend_from_slice(&client_marker());
        crate::testutil::write_stub(&sopen, &client);
        assert_eq!(real_sopen_in(&home, &bins), None, "the client");
        let mut app = client.clone();
        app.extend_from_slice(&app_marker());
        crate::testutil::write_stub(&sopen, &app);
        assert_eq!(
            real_sopen_in(&home, &bins).as_deref(),
            sopen.to_str(),
            "the app"
        );
        crate::testutil::write_stub(&sopen, b"#!/bin/sh\necho an old sopen\n");
        assert_eq!(real_sopen_in(&home, &bins).as_deref(), sopen.to_str());
        // On PATH but under the client's folder: ours.
        let ours = home.join(REMOTE_DIR).join("bin");
        crate::testutil::write_stub(ours.join("sopen"), b"#!/bin/sh\n");
        std::fs::remove_file(&sopen).unwrap();
        assert_eq!(real_sopen_in(&home, &ours), None);
    }
}
