//! The config file (spec §4a): `$SOPEN_CONFIG`, else `$XDG_CONFIG_HOME/sopen/config.toml`, else
//! `~/.config/sopen/config.toml` — the same rule on macOS and Linux. TOML with four keys:
//! `target = "<host>"`, the machine `sopen SOURCE` opens on when neither `--here`, `--target` nor
//! `SOPEN_TARGET` says; `fkeys = "function" | "system"`, whether the Mac's top row sends
//! F1…F12 without fn while sopen is in front (`"function"`, the default when the key is absent)
//! or sopen never touches that setting (`"system"`; `.prd/04-file-keys.md` §6.2, [`crate::fnkeys`]);
//! `pictures = "kitty" | "iterm2" | "sixel" | "blocks" | "none"`, which protocol `sopen --tui`
//! draws pictures with in place of its pick at start (`.prd/10-tui.md` §8, T20; `SOPEN_PICTURES`
//! overrides it in turn); and `screen = "local" | "remote"`, whether the screen `sopen --tui` is
//! looked at on is this machine's, in place of what `SSH_CONNECTION` / `SSH_TTY` say (10 §8, T12;
//! `SOPEN_SCREEN` overrides it in turn).
//! A key sopen does not know, a value it cannot use or a file that is not TOML is an error naming
//! the file — never ignored.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Where `sopen SOURCE` opens by default: `[user@]host`, as `--target` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The macOS F-key switch; absent = [`Fkeys::Function`]. Written only when set, so a file
    /// that never set it reads as it did before the key existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fkeys: Option<Fkeys>,
    /// The terminal's pictures (10 §8, T20): absent = the pick at start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Pictures>,
    /// The terminal's screen (10 §8, T12): absent = what the ssh variables say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<Screen>,
}

/// `screen` (10 §8, T12): whether the screen `sopen --tui` is looked at on is this machine's
/// (`local`: a video plays, its sound here) or another's (`remote`: its first frame and F12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Screen {
    Local,
    Remote,
}

impl Screen {
    /// Every value, in the order the errors name them.
    pub const ALL: [Screen; 2] = [Screen::Local, Screen::Remote];

    /// The word in the file, in `SOPEN_SCREEN` and in the help.
    pub fn word(self) -> &'static str {
        match self {
            Screen::Local => "local",
            Screen::Remote => "remote",
        }
    }

    /// The value a word names, exactly ([`Screen::word`]'s).
    pub fn of_word(word: &str) -> Option<Screen> {
        Screen::ALL.into_iter().find(|s| s.word() == word)
    }
}

/// `pictures` (10 §8): the protocol `sopen --tui` draws a picture with — kitty's graphics
/// protocol, iTerm2's inline images, sixel, half blocks (two pixels a cell, in cells), or none
/// (each picture its hand-off box).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pictures {
    Kitty,
    Iterm2,
    Sixel,
    Blocks,
    None,
}

impl Pictures {
    /// Every value, in the order the help and the errors name them.
    pub const ALL: [Pictures; 5] = [
        Pictures::Kitty,
        Pictures::Iterm2,
        Pictures::Sixel,
        Pictures::Blocks,
        Pictures::None,
    ];

    /// The word in the file, in `SOPEN_PICTURES` and in the help.
    pub fn word(self) -> &'static str {
        match self {
            Pictures::Kitty => "kitty",
            Pictures::Iterm2 => "iterm2",
            Pictures::Sixel => "sixel",
            Pictures::Blocks => "blocks",
            Pictures::None => "none",
        }
    }

    /// The value a word names, exactly ([`Pictures::word`]'s).
    pub fn of_word(word: &str) -> Option<Pictures> {
        Pictures::ALL.into_iter().find(|p| p.word() == word)
    }
}

/// `fkeys` (04 §6.2): what the Mac's top row sends while a sopen window is in front.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fkeys {
    /// F1…F12 without fn while sopen is in front: sopen switches `HIDFKeyMode` and restores it.
    #[default]
    Function,
    /// sopen never touches the setting.
    System,
}

impl Fkeys {
    /// The word in the file and on the command line.
    pub fn word(self) -> &'static str {
        match self {
            Fkeys::Function => "function",
            Fkeys::System => "system",
        }
    }
}

impl Config {
    /// `fkeys` as it applies: the default when the key is absent.
    pub fn fkeys(&self) -> Fkeys {
        self.fkeys.unwrap_or_default()
    }
}

/// The config file's path, from the environment.
pub fn path() -> Result<PathBuf> {
    path_from(
        std::env::var_os("SOPEN_CONFIG"),
        std::env::var_os("XDG_CONFIG_HOME"),
        directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()),
    )
}

fn path_from(
    explicit: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<PathBuf>,
) -> Result<PathBuf> {
    if let Some(file) = explicit.filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(file));
    }
    // The XDG rule: a relative XDG_CONFIG_HOME is invalid and ignored.
    if let Some(dir) = xdg_config_home
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
    {
        return Ok(dir.join("sopen").join("config.toml"));
    }
    let home = home.context("no home directory for the config file (set SOPEN_CONFIG)")?;
    Ok(home.join(".config").join("sopen").join("config.toml"))
}

/// Reads the config at `path`; no file is an empty config.
pub fn load(path: &Path) -> Result<Config> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    parse(&text).map_err(|problem| anyhow!("{}: {problem}", path.display()))
}

/// The config in `text`, or what is wrong with it in one line (`line N: …`).
pub fn parse(text: &str) -> std::result::Result<Config, String> {
    let config: Config = toml::from_str(text).map_err(|e| {
        let message = e.message().split_whitespace().collect::<Vec<_>>().join(" ");
        match e.span() {
            Some(span) => {
                let before = &text.as_bytes()[..span.start.min(text.len())];
                let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
                format!("line {line}: {message}")
            }
            None => message,
        }
    })?;
    if let Some(host) = &config.target {
        crate::forward::check_host(host).map_err(|problem| format!("target: {problem}"))?;
    }
    Ok(config)
}

/// `pictures` as `sopen --tui` reads it at start (10 §8): the file's own; an error only where it
/// is `pictures`' value that is wrong. A file wrong elsewhere — another key, its TOML — keeps the
/// start going as before `pictures` existed (the error is the switch's to say, when F12 reads
/// the target): its `pictures`, if that key reads, else none; so does a file that cannot be read.
pub fn pictures_at(path: &Path) -> Result<Option<Pictures>> {
    key_at(path, "pictures", |c| c.pictures, Pictures::of_word)
}

/// `screen` as `sopen --tui` reads it at start (10 §8, T12), by [`pictures_at`]'s rule: an error
/// only where `screen`'s own value is wrong.
pub fn screen_at(path: &Path) -> Result<Option<Screen>> {
    key_at(path, "screen", |c| c.screen, Screen::of_word)
}

/// The value of `key` at `path` ([`pictures_at`]'s rule): `of` the file read whole, else the key
/// read alone as `word` reads it; no key, or a file not read, is none.
fn key_at<T>(
    path: &Path,
    key: &str,
    of: impl FnOnce(&Config) -> Option<T>,
    word: impl FnOnce(&str) -> Option<T>,
) -> Result<Option<T>> {
    let err = match load(path) {
        Ok(config) => return Ok(of(&config)),
        Err(e) => e,
    };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let Some(value) = (text.parse::<toml::Table>().ok()).and_then(|t| t.get(key).cloned()) else {
        return Ok(None);
    };
    match value.as_str().and_then(word) {
        Some(value) => Ok(Some(value)),
        None => Err(err),
    }
}

/// Sets `target = host`. A file sopen cannot read is refused rather than replaced.
pub fn set_target(path: &Path, host: &str) -> Result<()> {
    crate::forward::check_host(host).map_err(anyhow::Error::msg)?;
    let mut config = load(path)?;
    config.target = Some(host.to_string());
    write(path, &config)
}

/// Removes `target`; returns whether it was set. The file stays — empty once nothing is left in
/// it — and no file is created when there is none.
pub fn unset_target(path: &Path) -> Result<bool> {
    let mut config = load(path)?;
    if config.target.take().is_none() {
        return Ok(false);
    }
    write(path, &config)?;
    Ok(true)
}

/// Sets `fkeys = "<word>"` (`sopen config fkeys function|system`), as [`set_target`] sets the
/// target. A file sopen cannot read is refused rather than replaced.
pub fn set_fkeys(path: &Path, fkeys: Fkeys) -> Result<()> {
    let mut config = load(path)?;
    config.fkeys = Some(fkeys);
    write(path, &config)
}

/// A new config file is private (it names the machines you use); a replaced one keeps its mode.
const NEW_FILE_MODE: u32 = 0o600;

/// Atomic replace: a temp file in the same directory, flushed, renamed over the config. A config
/// that is a symlink (a dotfiles checkout) has the file it points at replaced, so the link stays.
fn write(path: &Path, config: &Config) -> Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let text = toml::to_string(config).context("cannot encode the config")?;
    let dest = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::canonicalize(path)
            .with_context(|| format!("{} links to a file that is missing", path.display()))?,
        _ => path.to_path_buf(),
    };
    let dir = match dest.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let name = dest
        .file_name()
        .with_context(|| format!("{} is not a file name", dest.display()))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let mut temp_name = OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".sopen-{}-{nanos}", std::process::id()));
    let temp = dir.join(temp_name);
    let mode = match std::fs::metadata(&dest) {
        Ok(meta) => meta.permissions().mode() & 0o7777,
        Err(_) => NEW_FILE_MODE,
    };
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(NEW_FILE_MODE)
        .open(&temp)
        .with_context(|| format!("cannot create {}", temp.display()))?;
    // From here the temp is ours, and it is removed if it does not become the config. The mode
    // is set exactly (the umask applies only at creation).
    let written = file
        .set_permissions(std::fs::Permissions::from_mode(mode))
        .and_then(|()| file.write_all(text.as_bytes()))
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&temp, &dest));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e).with_context(|| format!("cannot write {}", dest.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_rule() {
        let home = Some(PathBuf::from("/h"));
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(
            path_from(os("/c/sopen.toml"), os("/x"), home.clone()).unwrap(),
            PathBuf::from("/c/sopen.toml")
        );
        assert_eq!(
            path_from(os(""), os("/x"), home.clone()).unwrap(),
            PathBuf::from("/x/sopen/config.toml")
        );
        assert_eq!(
            path_from(None, os("relative"), home.clone()).unwrap(),
            PathBuf::from("/h/.config/sopen/config.toml")
        );
        assert_eq!(
            path_from(None, None, home).unwrap(),
            PathBuf::from("/h/.config/sopen/config.toml")
        );
        assert!(path_from(None, None, None).is_err());
    }

    #[test]
    fn parse_the_one_key() {
        assert_eq!(parse("").unwrap(), Config::default());
        assert_eq!(
            parse("# where it opens\ntarget = \"me@box\"\n")
                .unwrap()
                .target,
            Some("me@box".to_string())
        );
    }

    #[test]
    fn unknown_keys_bad_toml_and_bad_hosts_are_errors() {
        let unknown = parse("target = \"box\"\ncolour = \"red\"\n").unwrap_err();
        assert!(unknown.starts_with("line 2: "), "{unknown}");
        assert!(unknown.contains("colour"), "{unknown}");
        let bad = parse("target = box\n").unwrap_err();
        assert!(bad.starts_with("line 1: "), "{bad}");
        assert!(!bad.contains('\n'), "{bad}");
        let not_a_host = parse("target = \"-oProxyCommand=x\"\n").unwrap_err();
        assert!(not_a_host.starts_with("target: "), "{not_a_host}");
        assert!(parse("target = 3\n").is_err());

        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config.toml");
        std::fs::write(&file, "colour = \"red\"\n").unwrap();
        let e = format!("{:#}", load(&file).unwrap_err());
        assert!(
            e.starts_with(&format!("{}: line 1: ", file.display())),
            "{e}"
        );
        assert_eq!(
            load(&tmp.path().join("none.toml")).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn set_and_unset() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a/b/config.toml");
        assert!(!unset_target(&file).unwrap(), "nothing to unset");
        assert!(!file.exists(), "unset creates no file");

        set_target(&file, "me@box").unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "target = \"me@box\"\n"
        );
        set_target(&file, "other").unwrap();
        assert_eq!(load(&file).unwrap().target.as_deref(), Some("other"));
        assert!(set_target(&file, "has space").is_err());
        assert!(set_target(&file, "box:/x").is_err());
        assert_eq!(load(&file).unwrap().target.as_deref(), Some("other"));

        assert!(unset_target(&file).unwrap());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
        assert_eq!(load(&file).unwrap(), Config::default());
        let left: Vec<_> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["config.toml"], "no temp left behind");

        // A file sopen cannot read is not replaced.
        std::fs::write(&file, "colour = \"red\"\n").unwrap();
        assert!(set_target(&file, "box").is_err());
        assert!(unset_target(&file).is_err());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "colour = \"red\"\n"
        );
    }

    /// 04 §8 K-F4, the file's half: `sopen config fkeys system` writes `fkeys = "system"`; the
    /// key is absent until set and reads as the default then (the other half, that sopen never
    /// opens IOHIDSystem, is `fnkeys::tests::kf4_system_never_opens_the_switch`).
    #[test]
    fn kf4_fkeys_is_set_as_the_target_is() {
        assert_eq!(parse("").unwrap().fkeys(), Fkeys::Function);
        assert_eq!(
            parse("fkeys = \"system\"\n").unwrap().fkeys(),
            Fkeys::System
        );
        assert_eq!(
            parse("fkeys = \"function\"\n").unwrap().fkeys,
            Some(Fkeys::Function)
        );
        for bad in ["fkeys = \"media\"\n", "fkeys = 1\n", "fkeys = \"System\"\n"] {
            let e = parse(bad).unwrap_err();
            assert!(e.starts_with("line 1: "), "{bad}: {e}");
        }

        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config.toml");
        set_fkeys(&file, Fkeys::System).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "fkeys = \"system\"\n"
        );
        set_target(&file, "box").unwrap();
        set_fkeys(&file, Fkeys::Function).unwrap();
        let config = load(&file).unwrap();
        assert_eq!(config.target.as_deref(), Some("box"), "the target is kept");
        assert_eq!(config.fkeys, Some(Fkeys::Function));
        assert!(unset_target(&file).unwrap());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "fkeys = \"function\"\n",
            "unsetting the target keeps fkeys"
        );

        // A file sopen cannot read is not replaced.
        std::fs::write(&file, "colour = \"red\"\n").unwrap();
        assert!(set_fkeys(&file, Fkeys::System).is_err());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "colour = \"red\"\n"
        );
    }

    /// TP-1's config half (10 §8, T20; X7-draw2): `pictures = "kitty" | "iterm2" | "sixel" |
    /// "blocks" | "none"`; absent until set; any other value is an error naming its line, as every
    /// key's. Each word reads back as itself, the file's and `SOPEN_PICTURES`' alike.
    #[test]
    fn tp1_pictures_is_one_of_five_words() {
        assert_eq!(parse("").unwrap().pictures, None);
        for p in Pictures::ALL {
            let text = format!("target = \"box\"\npictures = \"{}\"\n", p.word());
            assert_eq!(parse(&text).unwrap().pictures, Some(p), "{text}");
            assert_eq!(Pictures::of_word(p.word()), Some(p));
        }
        let words: Vec<&str> = Pictures::ALL.iter().map(|p| p.word()).collect();
        assert_eq!(words, ["kitty", "iterm2", "sixel", "blocks", "none"]);
        for bad in [
            "pictures = \"halfblocks\"\n",
            "pictures = 1\n",
            "pictures = \"Kitty\"\n",
            "pictures = \"iTerm2\"\n",
        ] {
            let e = parse(bad).unwrap_err();
            assert!(e.starts_with("line 1: "), "{bad}: {e}");
        }
        assert_eq!(Pictures::of_word("Sixel"), None);
    }

    /// At `sopen --tui`'s start (10 §8): `pictures`' wrong value is the file's error; a file wrong
    /// elsewhere starts as it did before the key, its readable `pictures` kept; no file, none.
    #[test]
    fn tp1_pictures_at_start_errs_only_on_its_own_value() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config.toml");
        assert_eq!(pictures_at(&file).unwrap(), None, "no file");
        let cases = [
            ("pictures = \"kitty\"\n", Some(Pictures::Kitty)),
            ("colour = \"red\"\n", None),
            (
                "colour = \"red\"\npictures = \"none\"\n",
                Some(Pictures::None),
            ),
            (
                "colour = \"red\"\npictures = \"sixel\"\n",
                Some(Pictures::Sixel),
            ),
            (
                "colour = \"red\"\npictures = \"blocks\"\n",
                Some(Pictures::Blocks),
            ),
            ("target = \n", None),
        ];
        for (text, want) in cases {
            std::fs::write(&file, text).unwrap();
            assert_eq!(pictures_at(&file).unwrap(), want, "{text:?}");
        }
        for bad in ["pictures = \"tmux\"\n", "colour = \"red\"\npictures = 2\n"] {
            std::fs::write(&file, bad).unwrap();
            let e = format!("{:#}", pictures_at(&file).unwrap_err());
            assert!(
                e.starts_with(&format!("{}: line ", file.display())),
                "{bad:?}: {e}"
            );
        }
    }

    /// X7-screen's config half (10 §8, T12): `screen = "local" | "remote"`; absent until set; any
    /// other value is an error naming its line, as every key's.
    #[test]
    fn x7_screen_is_local_or_remote() {
        assert_eq!(parse("").unwrap().screen, None);
        for s in Screen::ALL {
            let text = format!("target = \"box\"\nscreen = \"{}\"\n", s.word());
            assert_eq!(parse(&text).unwrap().screen, Some(s), "{text}");
            assert_eq!(Screen::of_word(s.word()), Some(s));
        }
        let words: Vec<&str> = Screen::ALL.iter().map(|s| s.word()).collect();
        assert_eq!(words, ["local", "remote"]);
        for bad in [
            "screen = \"far\"\n",
            "screen = true\n",
            "screen = \"Remote\"\n",
        ] {
            let e = parse(bad).unwrap_err();
            assert!(e.starts_with("line 1: "), "{bad}: {e}");
        }
        assert_eq!(Screen::of_word("LOCAL"), None);
    }

    /// At start (10 §8): `screen`'s wrong value is the file's error; a file wrong elsewhere starts,
    /// its readable `screen` kept; `pictures` and `screen` each read alone, so one's wrong value
    /// is never the other's error.
    #[test]
    fn x7_screen_at_start_errs_only_on_its_own_value() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config.toml");
        assert_eq!(screen_at(&file).unwrap(), None, "no file");
        let cases = [
            ("screen = \"remote\"\n", Some(Screen::Remote)),
            ("colour = \"red\"\n", None),
            (
                "colour = \"red\"\nscreen = \"local\"\n",
                Some(Screen::Local),
            ),
            (
                "pictures = \"tmux\"\nscreen = \"remote\"\n",
                Some(Screen::Remote),
            ),
            ("target = \n", None),
        ];
        for (text, want) in cases {
            std::fs::write(&file, text).unwrap();
            assert_eq!(screen_at(&file).unwrap(), want, "{text:?}");
        }
        for bad in ["screen = \"far\"\n", "colour = \"red\"\nscreen = 2\n"] {
            std::fs::write(&file, bad).unwrap();
            let e = format!("{:#}", screen_at(&file).unwrap_err());
            assert!(
                e.starts_with(&format!("{}: line ", file.display())),
                "{bad:?}: {e}"
            );
        }
        std::fs::write(&file, "pictures = \"kitty\"\nscreen = \"far\"\n").unwrap();
        assert_eq!(pictures_at(&file).unwrap(), Some(Pictures::Kitty));
        assert!(screen_at(&file).is_err());
    }

    #[test]
    fn a_new_config_is_private_and_a_replaced_one_keeps_its_mode() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o7777;
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config.toml");
        set_target(&file, "box").unwrap();
        assert_eq!(mode(&file), 0o600);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        set_target(&file, "other").unwrap();
        assert_eq!(mode(&file), 0o640);
        assert!(unset_target(&file).unwrap());
        assert_eq!(mode(&file), 0o640);
    }

    #[test]
    fn a_symlinked_config_keeps_its_link() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("dotfiles/sopen.toml");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, "").unwrap();
        let link = tmp.path().join("config.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        set_target(&link, "box").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "target = \"box\"\n"
        );
    }
}
