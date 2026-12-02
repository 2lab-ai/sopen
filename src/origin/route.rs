//! Which `sopen B` is the login (16 §2): one argument, no `:` and no `/` in it, nothing at `./B`
//! (not even a link), and `B` a literal `Host` name in `~/.ssh/config` or a file it `Include`s.
//! Anything else keeps today's meaning (an existing path, or a new text file, ED-new).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// How deep `Include`s are followed, as ssh does (`READCONF_MAX_DEPTH`, readconf.c).
const INCLUDE_DEPTH: usize = 16;

/// `B` when `args` (the command line after the program) is `sopen B` the login, read against
/// the owner's config under `home` and the working folder `cwd`.
pub fn login_alias(args: &[OsString], home: Option<&Path>, cwd: &Path) -> Option<String> {
    let [arg] = args else {
        return None;
    };
    let alias = arg.to_str()?;
    if alias.contains([':', '/']) || crate::forward::check_host(alias).is_err() {
        return None;
    }
    // `./B` always means the file: anything there, a link that points nowhere included.
    match std::fs::symlink_metadata(cwd.join(alias)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    let home = home?;
    let ssh_dir = home.join(".ssh");
    let hosts = literal_hosts(&ssh_dir.join("config"), &ssh_dir, home);
    // ssh matches a destination against `Host` lowercased (ssh.c `lowercase(host)`).
    hosts
        .iter()
        .any(|host| host.eq_ignore_ascii_case(alias))
        .then(|| alias.to_string())
}

/// The literal names of the `Host` lines of `config` and of the files it `Include`s: patterns
/// with no `*` or `?` that are not negated. `ssh_dir` is where a relative `Include` is read from
/// (`~/.ssh`), `home` what `~` means. A file that cannot be read adds nothing.
pub fn literal_hosts(config: &Path, ssh_dir: &Path, home: &Path) -> Vec<String> {
    let mut hosts = Vec::new();
    read_config(config, ssh_dir, home, 0, &mut hosts);
    hosts
}

fn read_config(config: &Path, ssh_dir: &Path, home: &Path, depth: usize, hosts: &mut Vec<String>) {
    if depth > INCLUDE_DEPTH {
        return;
    }
    let Ok(text) = std::fs::read_to_string(config) else {
        return;
    };
    for line in text.lines() {
        let Some((keyword, words)) = directive(line) else {
            continue;
        };
        if keyword.eq_ignore_ascii_case("host") {
            hosts.extend(
                words
                    .into_iter()
                    .filter(|w| !w.starts_with('!') && !w.contains(['*', '?'])),
            );
        } else if keyword.eq_ignore_ascii_case("include") {
            for word in words {
                for file in include_files(&word, ssh_dir, home) {
                    read_config(&file, ssh_dir, home, depth + 1, hosts);
                }
            }
        }
    }
}

/// A config line's keyword and its words (`Keyword arg …` or `Keyword=arg …`; double quotes
/// group a word, as ssh's `argv_split` does); `None` for a blank line or a comment.
fn directive(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let (keyword, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    Some((keyword.to_string(), words(rest)))
}

/// `text` split at whitespace, a `"…"` one word, a `#` at a word's start ending the line.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(&first) = chars.peek() else {
            return words;
        };
        if first == '#' {
            return words;
        }
        let mut word = String::new();
        if first == '"' {
            chars.next();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                word.push(c);
            }
        } else {
            while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                word.push(c);
            }
        }
        words.push(word);
    }
}

/// The files an `Include` word names: `~` is `home`, a relative path is under `ssh_dir`, and
/// `*` / `?` in any component match names in that folder (as `glob(3)` does for ssh), sorted.
fn include_files(word: &str, ssh_dir: &Path, home: &Path) -> Vec<PathBuf> {
    let path = match word.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if word.starts_with('/') => PathBuf::from(word),
        None => ssh_dir.join(word),
    };
    let mut found = vec![PathBuf::from("/")];
    for part in path.components().skip(1) {
        let part = part.as_os_str().to_string_lossy();
        let mut next = Vec::new();
        for dir in &found {
            if !part.contains(['*', '?']) {
                next.push(dir.join(part.as_ref()));
                continue;
            }
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|name| !name.starts_with('.') && matches(&part, name))
                .collect();
            names.sort();
            next.extend(names.into_iter().map(|name| dir.join(name)));
        }
        found = next;
    }
    found.into_iter().filter(|p| p.is_file()).collect()
}

/// `name` matches the glob `pattern` (`*` any run, `?` one character).
fn matches(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    /// A home with `~/.ssh/config` = `config`, and an empty working folder.
    fn home(config: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let cwd = tmp.path().join("cwd");
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(home.join(".ssh/config"), config).unwrap();
        (tmp, home, cwd)
    }

    /// SS-2: a Host alias with no `./B` is the login; `./B` there (a file, a dangling link) is
    /// the file; a name that is no literal Host is not.
    #[test]
    fn ss2_sopen_b_is_the_login_only_for_a_literal_host_with_nothing_at_dot_b() {
        let (_tmp, home, cwd) = home(
            "Host box other\n  User me\nHost *.lan !nope web?\nHost=eq\n\
             Host \"quoted\"\nMatch host matched\n",
        );
        let login = |arg: &str| login_alias(&args(&[arg]), Some(&home), &cwd);
        assert_eq!(login("box").as_deref(), Some("box"));
        assert_eq!(login("other").as_deref(), Some("other"));
        assert_eq!(login("eq").as_deref(), Some("eq"));
        assert_eq!(login("quoted").as_deref(), Some("quoted"));
        // ssh lowercases the destination before it matches.
        assert_eq!(login("BOX").as_deref(), Some("BOX"));
        for not in ["x.lan", "nope", "!nope", "web1", "matched", "absent"] {
            assert_eq!(login(not), None, "{not}");
        }
        // `./B` always means the file.
        std::fs::write(cwd.join("box"), b"").unwrap();
        assert_eq!(login("box"), None);
        std::os::unix::fs::symlink("nowhere", cwd.join("other")).unwrap();
        assert_eq!(login("other"), None);
        // One argument, no `:` or `/`, not an option.
        assert_eq!(login_alias(&args(&["eq", "x"]), Some(&home), &cwd), None);
        for arg in ["eq:", "eq/", "-eq", ""] {
            assert_eq!(login(arg), None, "{arg}");
        }
        assert_eq!(login_alias(&args(&["eq"]), None, &cwd), None);
    }

    /// `Include`: relative to `~/.ssh`, `~/`, absolute, globbed, nested — and a loop ends.
    #[test]
    fn hosts_come_from_included_files_too() {
        let (_tmp, home, cwd) = home("Include config.d/*.conf ~/more \"/nowhere/x\"\nHost top\n");
        let d = home.join(".ssh/config.d");
        std::fs::create_dir_all(&d).unwrap();
        // Relative to `~/.ssh`, whichever file includes it (ssh_config(5)).
        std::fs::write(d.join("a.conf"), "Host fromglob\n  Include deeper\n").unwrap();
        std::fs::write(d.join("b.txt"), "Host notglobbed\n").unwrap();
        std::fs::write(d.join(".hidden.conf"), "Host hidden\n").unwrap();
        std::fs::write(
            home.join(".ssh/deeper"),
            "Host deep\nInclude ~/.ssh/deeper\n",
        )
        .unwrap();
        std::fs::write(home.join("more"), "host lower\n").unwrap();
        let hosts = literal_hosts(&home.join(".ssh/config"), &home.join(".ssh"), &home);
        for host in ["top", "fromglob", "deep", "lower"] {
            assert!(hosts.contains(&host.to_string()), "{host} in {hosts:?}");
        }
        for host in ["notglobbed", "hidden"] {
            assert!(!hosts.contains(&host.to_string()), "{host} in {hosts:?}");
        }
        assert_eq!(
            login_alias(&args(&["deep"]), Some(&home), &cwd).as_deref(),
            Some("deep")
        );
    }

    #[test]
    fn globs_match_as_glob_does() {
        assert!(matches("*.conf", "a.conf"));
        assert!(matches("a?c", "abc"));
        assert!(matches("*", ""));
        assert!(!matches("*.conf", "a.conf.bak"));
        assert!(matches("*.conf*", "a.conf.bak"));
        assert!(!matches("a?c", "ac"));
    }
}
