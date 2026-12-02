//! The run folder and the install on B, over the session's SFTP (16 §3.3, §3.4).
//!
//! - **Run folder**: the first of `$XDG_RUNTIME_DIR/sopen`, `~/.sopen/run`, `/tmp/sopen-<uid>`
//!   where `<dir>/<16 hex>.sock` fits 100 bytes, made 0700 and then lstat-checked — a folder,
//!   not a link, B's uid's, `mode & 077 == 0` — else the next.
//! - **The client**: `~/.local/share/sopen/remote/<sha12>/sopen`, reused when its SHA-256 is the
//!   embedded one. Else written to `…/remote/.tmp-<random>` (exclusive create, the folder chain
//!   made 0700 first, 0755 by handle), read back and hashed here, and published without
//!   replacing — a link, or SFTP's plain rename where the server has no `hardlink@` — a damaged
//!   one removed first. A second installer finds the winner and checks its hash.
//! - **The launchers**: `…/remote/bin/sopen` execs the client; `~/.local/bin/sopen` is the same
//!   launcher only when B has no real sopen and `~/.local/bin` is on the login PATH, never
//!   replacing anything there.

use crate::remote::ops::{is_taken, FileOps};
use crate::remote::{hash_of, Like};
use anyhow::{anyhow, bail, Context, Result};
use origin_proto::session::{self, launcher_script, REMOTE_DIR};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

/// The client for B, carried in this binary (or, in a debug build, given by a test).
#[derive(Clone, Copy)]
pub struct Client<'a> {
    pub bytes: &'a [u8],
    pub sha256: [u8; 32],
}

impl Client<'_> {
    /// The first 12 hex digits of its SHA-256: its folder's name.
    pub fn sha12(&self) -> String {
        hex(&self.sha256)[..12].to_string()
    }
}

/// `bytes` as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the install left on B.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The client, `~/.local/share/sopen/remote/<sha12>/sopen`.
    pub client: String,
    /// Its folder, first on the session's PATH.
    pub client_dir: String,
    /// `~/.local/share/sopen/remote/bin/sopen`.
    pub launcher: String,
    pub local_bin: LocalBin,
}

/// `~/.local/bin/sopen` (16 §3.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalBin {
    /// Made now, as the launcher.
    Created,
    /// A launcher is there already (an earlier session's): left as it is.
    Kept,
    /// Something else is there: left as it is, and the first line says how to put the
    /// launcher's folder on PATH.
    Other,
    /// B has a real sopen: nothing is made.
    RealSopen,
    /// `~/.local/bin` is not on the login PATH: nothing is made.
    NotOnPath,
}

/// The run folder on B (16 §3.3): the first that fits, is made and checks, else `None`.
pub fn run_dir(
    fs: &mut dyn FileOps,
    runtime_dir: Option<&str>,
    home: &str,
    uid: u32,
) -> Option<String> {
    let dirs = session::run_dirs(runtime_dir.map(Path::new), Some(Path::new(home)), uid);
    for dir in dirs {
        if !session::socket_fits(&dir) {
            continue;
        }
        let Some(dir) = dir.to_str().map(str::to_string) else {
            continue;
        };
        // `~/.sopen/run`: its parent too, 0700.
        if dir.ends_with("/.sopen/run") {
            let _ = make_dir(fs, &format!("{home}/.sopen"));
        }
        if let Err(e) = make_dir(fs, &dir) {
            crate::debug!("run folder {dir}: {e:#}");
            continue;
        }
        match fs.lstat_opt(&dir) {
            Ok(Some(st))
                if st.is_dir && !st.is_symlink && st.uid == Some(uid) && st.mode & 0o077 == 0 =>
            {
                return Some(dir)
            }
            got => crate::debug!("run folder {dir} refused: {got:?}"),
        }
    }
    None
}

/// `path` made 0700, or already there (what is there is checked by its caller).
fn make_dir(fs: &mut dyn FileOps, path: &str) -> Result<()> {
    match fs.make_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if is_taken(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

/// A temporary a killed install left is removed once it is older than this.
const STALE: std::time::Duration = std::time::Duration::from_secs(86_400);

/// `path` made if it is not there, then checked: a folder itself (not a link to one), B's
/// `uid`'s. Nothing is ever removed through a folder of the client's tree that fails this — a
/// link there would point a removal at a file outside it.
fn ours_dir(fs: &mut dyn FileOps, path: &str, uid: u32) -> Result<crate::remote::Stat> {
    make_dir(fs, path).with_context(|| format!("cannot make {path} on B"))?;
    match fs.lstat_opt(path)? {
        Some(st) if st.is_dir && !st.is_symlink && st.uid == Some(uid) => Ok(st),
        Some(st) if st.is_symlink => bail!("{path} on B is a link, not sopen's own folder"),
        Some(st) if st.is_dir => bail!(
            "{path} on B is owned by uid {}, not this account (uid {uid})",
            st.uid.map_or_else(|| "?".to_string(), |u| u.to_string())
        ),
        _ => bail!("{path} on B is not a folder"),
    }
}

/// Installs `client` under B's `home` (16 §3.4) and its launchers. `real`: B has a real sopen;
/// `on_path`: `~/.local/bin` is on the login PATH; `uid`: B's account, whose every folder of the
/// client's tree must be. `staging` is a private folder of this machine for the bytes on their
/// way; `random` names the temporaries.
#[allow(clippy::too_many_arguments)]
pub fn install(
    fs: &mut dyn FileOps,
    home: &str,
    client: Client,
    real: bool,
    on_path: bool,
    uid: u32,
    staging: &Path,
    random: &mut dyn FnMut() -> u64,
) -> Result<Installed> {
    let remote = format!("{home}/{REMOTE_DIR}");
    // The folders above the tree are the owner's (a dotfile manager may link them): made when
    // missing, never removed from.
    let mut chain = String::from(home);
    let parts: Vec<&str> = REMOTE_DIR.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        chain = format!("{chain}/{part}");
        make_dir(fs, &chain).with_context(|| format!("cannot make {chain} on B"))?;
    }
    let owner = ours_dir(fs, &remote, uid)?;
    let like = Like {
        mode: 0o755,
        uid: owner.uid.unwrap_or(0),
        gid: owner.gid.unwrap_or(0),
    };
    sweep_stale(fs, &remote, staging);
    let client_dir = format!("{remote}/{}", client.sha12());
    ours_dir(fs, &client_dir, uid)?;
    let target = format!("{client_dir}/sopen");
    let ours = |fs: &mut dyn FileOps, path: &str| -> Result<bool> {
        match fs.lstat_opt(path)? {
            Some(st) if st.is_file && !st.is_symlink => {
                Ok(hash_of(fs, path)?.sha256 == client.sha256)
            }
            Some(_) => Ok(false),
            None => bail!("{path} is not there"),
        }
    };
    let staged = Staged::new(staging, client.bytes, random)?;
    let reused = match fs.lstat_opt(&target)? {
        None => false,
        Some(_) if ours(fs, &target)? => true,
        // A damaged install is replaced, never trusted.
        Some(_) => {
            fs.remove(&target)
                .with_context(|| format!("cannot remove the damaged client {target} on B"))?;
            false
        }
    };
    if !reused {
        let temp = upload(fs, &remote, &staged, like, client.sha256, random)?;
        publish(
            fs,
            &temp,
            &target,
            &remote,
            &mut |fs: &mut dyn FileOps, path: &str| ours(fs, path),
        )?;
    }
    drop(staged);
    let launcher_text = launcher_script(&target);
    let bin = format!("{remote}/bin");
    ours_dir(fs, &bin, uid)?;
    let launcher = format!("{bin}/sopen");
    let is_launcher = |fs: &mut dyn FileOps, path: &str| -> Result<bool> {
        Ok(match fs.lstat_opt(path)? {
            Some(st) if st.is_file && !st.is_symlink => {
                fs.read_head(path, launcher_text.len() + 1)? == launcher_text.as_bytes()
            }
            _ => false,
        })
    };
    if !(fs.lstat_opt(&launcher)?.is_some() && is_launcher(fs, &launcher)?) {
        let staged = Staged::new(staging, launcher_text.as_bytes(), random)?;
        if fs.lstat_opt(&launcher)?.is_some() {
            // Ours, from another client's install: it is made again for this one.
            fs.remove(&launcher)?;
        }
        let temp = upload(
            fs,
            &remote,
            &staged,
            like,
            sha(launcher_text.as_bytes()),
            random,
        )?;
        publish(
            fs,
            &temp,
            &launcher,
            &remote,
            &mut |fs: &mut dyn FileOps, p: &str| is_launcher(fs, p),
        )?;
    }
    let local_bin = if real {
        LocalBin::RealSopen
    } else if !on_path {
        LocalBin::NotOnPath
    } else {
        local_bin(fs, home, launcher_text.as_bytes(), like, staging, random)?
    };
    Ok(Installed {
        client: target,
        client_dir,
        launcher,
        local_bin,
    })
}

/// `~/.local/bin/sopen` as the launcher, never over anything there.
fn local_bin(
    fs: &mut dyn FileOps,
    home: &str,
    text: &[u8],
    like: Like,
    staging: &Path,
    random: &mut dyn FnMut() -> u64,
) -> Result<LocalBin> {
    let dir = format!("{home}/.local/bin");
    let path = format!("{dir}/sopen");
    if let Some(st) = fs.lstat_opt(&path)? {
        let launcher = st.is_file && !st.is_symlink && fs.read_head(&path, text.len() + 1)? == text;
        return Ok(if launcher {
            LocalBin::Kept
        } else {
            LocalBin::Other
        });
    }
    if fs.lstat_opt(&dir)?.is_none() {
        // On the login PATH but not made yet: as `mkdir` makes it.
        match fs.make_folder(&dir) {
            Ok(()) => {}
            Err(e) if is_taken(&e) => {}
            Err(e) => return Err(e),
        }
    }
    let staged = Staged::new(staging, text, random)?;
    let temp = upload(fs, &dir, &staged, like, sha(text), random)?;
    match publish_new(fs, &temp, &path, &dir) {
        Ok(()) => {
            // A link leaves the temporary's name; a rename has taken it already.
            let _ = fs.remove(&temp);
            Ok(LocalBin::Created)
        }
        Err(e) if is_taken(&e) => {
            let _ = fs.remove(&temp);
            Ok(LocalBin::Other)
        }
        Err(e) => {
            let _ = fs.remove(&temp);
            Err(e)
        }
    }
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}

/// The bytes in a private file of this machine (`create_from` reads a local file), removed when
/// this goes.
struct Staged(std::path::PathBuf);

impl Staged {
    fn new(dir: &Path, bytes: &[u8], random: &mut dyn FnMut() -> u64) -> Result<Staged> {
        let path = dir.join(format!("remote-client-{:016x}.tmp", random()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("cannot stage the client in {}", dir.display()))?;
        let staged = Staged(path);
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(staged)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `staged` written to a new `<dir>/.tmp-<random>` on B (exclusive create, `like`'s mode by
/// handle), read back and hashed here against `sha256`: the temporary's path. A copy that does
/// not read back as `sha256` is removed and refused.
fn upload(
    fs: &mut dyn FileOps,
    dir: &str,
    staged: &Staged,
    like: Like,
    sha256: [u8; 32],
    random: &mut dyn FnMut() -> u64,
) -> Result<String> {
    let temp = format!("{dir}/.tmp-{:016x}", random());
    if let Err(e) = fs.create_from(&staged.0, &temp, Some(like)) {
        if e.created == crate::remote::Created::Yes {
            let _ = fs.remove(&temp);
        }
        return Err(e.error.context(format!("cannot write {temp} on B")));
    }
    let read = hash_of(fs, &temp);
    if !matches!(&read, Ok(up) if up.sha256 == sha256) {
        let _ = fs.remove(&temp);
        return Err(match read {
            Err(e) => e.context(format!("cannot read {temp} back on B")),
            Ok(_) => anyhow!("{temp} on B does not read back as it was written; it was removed"),
        });
    }
    Ok(temp)
}

/// `temp` published as `target` without replacing anything; when another installer was first,
/// its file is kept if `good` says so, else removed and `temp` put there. `temp` never stays.
fn publish(
    fs: &mut dyn FileOps,
    temp: &str,
    target: &str,
    dir: &str,
    good: &mut dyn FnMut(&mut dyn FileOps, &str) -> Result<bool>,
) -> Result<()> {
    let got = publish_kept(fs, temp, target, dir, good);
    // A link leaves the temporary's name, a failure leaves the file: it goes either way.
    let _ = fs.remove(temp);
    got
}

/// [`publish`] without the temporary's removal.
fn publish_kept(
    fs: &mut dyn FileOps,
    temp: &str,
    target: &str,
    dir: &str,
    good: &mut dyn FnMut(&mut dyn FileOps, &str) -> Result<bool>,
) -> Result<()> {
    for _ in 0..2 {
        match publish_new(fs, temp, target, dir) {
            Ok(()) => return Ok(()),
            Err(e) if is_taken(&e) => {
                if good(fs, target)? {
                    return Ok(());
                }
                fs.remove(target)
                    .with_context(|| format!("cannot remove the damaged {target} on B"))?;
            }
            Err(e) => return Err(e),
        }
    }
    bail!("{target} on B kept changing while it was installed")
}

/// The temporaries a killed install left — `.tmp-*` files in the tree's folder on B,
/// `remote-client-*.tmp` in `staging` here — removed once older than [`STALE`]; a younger one
/// may be another install's, at work.
fn sweep_stale(fs: &mut dyn FileOps, remote: &str, staging: &Path) {
    let now = std::time::SystemTime::now();
    let old = |mtime: std::time::SystemTime| now.duration_since(mtime).is_ok_and(|age| age > STALE);
    for name in fs.list_dir(remote).unwrap_or_default() {
        if !name.starts_with(".tmp-") {
            continue;
        }
        let path = format!("{remote}/{name}");
        if let Ok(Some(st)) = fs.lstat_opt(&path) {
            if st.is_file && !st.is_symlink && old(st.mtime) {
                let _ = fs.remove(&path);
            }
        }
    }
    for entry in std::fs::read_dir(staging).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with("remote-client-") && name.ends_with(".tmp")) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_file() && meta.modified().is_ok_and(old) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `temp` as `target`, never replacing: a hard link where the server has `hardlink@` (16 §3.4),
/// else SFTP's plain rename, which OpenSSH refuses onto an existing name (`Cargo.toml:37-42`) —
/// probed once per connection as the browser's copies are. An existing `target` is
/// [`crate::remote::ops::Taken`].
fn publish_new(fs: &mut dyn FileOps, temp: &str, target: &str, dir: &str) -> Result<()> {
    if fs.can_link() {
        return match fs.link_new(temp, target) {
            Ok(()) => Ok(()),
            Err(e) => match fs.lstat_opt(target) {
                Ok(Some(_)) => Err(crate::remote::ops::taken(target)),
                _ => Err(e),
            },
        };
    }
    fs.publish_probe(dir)?;
    fs.publish_new(temp, target).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::{LocalFs, RemoteFs};

    struct Fixture {
        _tmp: tempfile::TempDir,
        home: String,
        staging: std::path::PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let staging = tmp.path().join("staging");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&staging).unwrap();
        Fixture {
            home: home.to_str().unwrap().to_string(),
            staging,
            _tmp: tmp,
        }
    }

    fn counter() -> impl FnMut() -> u64 {
        let mut n = 0;
        move || {
            n += 1;
            n
        }
    }

    const BYTES: &[u8] = b"\x7fELF a client of the test";

    fn client() -> Client<'static> {
        Client {
            bytes: BYTES,
            sha256: sha(BYTES),
        }
    }

    fn installed(f: &Fixture, real: bool, on_path: bool) -> Result<Installed> {
        install(
            &mut LocalFs::new(),
            &f.home,
            client(),
            real,
            on_path,
            unsafe { libc::geteuid() },
            &f.staging,
            &mut counter(),
        )
    }

    /// Nothing but the client's folders and files: no temporary left on B or here.
    fn no_temporaries(f: &Fixture) {
        let remote = format!("{}/{REMOTE_DIR}", f.home);
        for dir in [remote.clone(), format!("{}/.local/bin", f.home)] {
            for entry in std::fs::read_dir(&dir).into_iter().flatten() {
                let name = entry.unwrap().file_name();
                assert!(
                    !name.to_string_lossy().starts_with(".tmp-"),
                    "{name:?} in {dir}"
                );
            }
        }
        assert_eq!(std::fs::read_dir(&f.staging).unwrap().count(), 0);
    }

    fn mode(path: &str) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    /// SS-5: the client and its launcher, 0755; the folders 0700; reused the next time.
    #[test]
    fn ss5_the_client_is_installed_once_and_reused() {
        let f = fixture();
        let got = installed(&f, false, false).unwrap();
        let sha12 = client().sha12();
        assert_eq!(got.client, format!("{}/{REMOTE_DIR}/{sha12}/sopen", f.home));
        assert_eq!(std::fs::read(&got.client).unwrap(), BYTES);
        assert_eq!(mode(&got.client), 0o755);
        assert_eq!(
            std::fs::read_to_string(&got.launcher).unwrap(),
            launcher_script(&got.client)
        );
        assert_eq!(mode(&got.launcher), 0o755);
        assert_eq!(mode(&format!("{}/{REMOTE_DIR}", f.home)), 0o700);
        assert_eq!(got.local_bin, LocalBin::NotOnPath);
        no_temporaries(&f);
        // Reuse: the same inode, nothing written again.
        use std::os::unix::fs::MetadataExt;
        let ino = std::fs::metadata(&got.client).unwrap().ino();
        let again = installed(&f, false, false).unwrap();
        assert_eq!(again, got);
        assert_eq!(std::fs::metadata(&got.client).unwrap().ino(), ino);
        no_temporaries(&f);
    }

    /// SS-5: a damaged installed client is removed and replaced, never trusted.
    #[test]
    fn ss5_a_damaged_client_is_replaced() {
        let f = fixture();
        let got = installed(&f, false, false).unwrap();
        std::fs::remove_file(&got.client).unwrap();
        std::fs::write(&got.client, b"damaged").unwrap();
        let again = installed(&f, false, false).unwrap();
        assert_eq!(std::fs::read(&again.client).unwrap(), BYTES);
        no_temporaries(&f);
    }

    /// SS-5: a copy that does not read back as the embedded hash is refused and removed.
    #[test]
    fn ss5_a_corrupted_upload_is_refused() {
        let f = fixture();
        let wrong = Client {
            bytes: BYTES,
            sha256: sha(b"what the build embedded"),
        };
        let err = install(
            &mut LocalFs::new(),
            &f.home,
            wrong,
            false,
            false,
            unsafe { libc::geteuid() },
            &f.staging,
            &mut counter(),
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("does not read back"), "{err:#}");
        let target = format!("{}/{REMOTE_DIR}/{}/sopen", f.home, wrong.sha12());
        assert!(!Path::new(&target).exists());
        no_temporaries(&f);
    }

    /// SS-5: the temporary is created exclusively — one already at its name is never written.
    #[test]
    fn ss5_the_temporary_is_an_exclusive_create() {
        let f = fixture();
        let remote = format!("{}/{REMOTE_DIR}", f.home);
        std::fs::create_dir_all(&remote).unwrap();
        // The counter's first temporary name.
        let squatter = format!("{remote}/.tmp-{:016x}", 2u64);
        std::fs::write(&squatter, b"someone else's").unwrap();
        let err = installed(&f, false, false).unwrap_err();
        assert!(format!("{err:#}").contains("cannot write"), "{err:#}");
        assert_eq!(std::fs::read(&squatter).unwrap(), b"someone else's");
    }

    /// SS-5: two installers — the second finds the winner's file and keeps it when its hash is
    /// right; replaces it when it is not; its own temporary goes either way.
    #[test]
    fn ss5_two_installers_one_winner() {
        let f = fixture();
        let mut fs = LocalFs::new();
        let dir = format!("{}/x", f.home);
        std::fs::create_dir_all(&dir).unwrap();
        let (temp, target) = (format!("{dir}/.tmp-1"), format!("{dir}/sopen"));
        for (winner, kept) in [(BYTES, true), (&b"half written"[..], false)] {
            std::fs::write(&temp, b"mine").unwrap();
            let _ = std::fs::remove_file(&target);
            std::fs::write(&target, winner).unwrap();
            publish(
                &mut fs,
                &temp,
                &target,
                &dir,
                &mut |fs: &mut dyn FileOps, p: &str| Ok(fs.read_head(p, 64)? == BYTES),
            )
            .unwrap();
            let now = std::fs::read(&target).unwrap();
            assert_eq!(now == BYTES, kept);
            assert_eq!(now == b"mine", !kept);
            assert!(!Path::new(&temp).exists());
        }
        // And two whole installs at once end with one good client.
        let threads: Vec<_> = (0..2)
            .map(|i| {
                let (home, staging) = (f.home.clone(), f.staging.clone());
                std::thread::spawn(move || {
                    let mut n = 100 * (i + 1);
                    install(
                        &mut LocalFs::new(),
                        &home,
                        client(),
                        false,
                        false,
                        unsafe { libc::geteuid() },
                        &staging,
                        &mut move || {
                            n += 1;
                            n
                        },
                    )
                })
            })
            .collect();
        for t in threads {
            let got = t.join().unwrap().unwrap();
            assert_eq!(std::fs::read(&got.client).unwrap(), BYTES);
        }
        no_temporaries(&f);
    }

    /// SS-5: `~/.local/bin/sopen` only without a real sopen and with `~/.local/bin` on the login
    /// PATH, and never over anything there.
    #[test]
    fn ss5_local_bin_only_by_its_rule_and_never_replacing() {
        let f = fixture();
        let local = format!("{}/.local/bin/sopen", f.home);
        assert_eq!(
            installed(&f, true, true).unwrap().local_bin,
            LocalBin::RealSopen
        );
        assert!(!Path::new(&local).exists());
        assert_eq!(
            installed(&f, false, false).unwrap().local_bin,
            LocalBin::NotOnPath
        );
        assert!(!Path::new(&local).exists());
        let got = installed(&f, false, true).unwrap();
        assert_eq!(got.local_bin, LocalBin::Created);
        assert_eq!(
            std::fs::read_to_string(&local).unwrap(),
            launcher_script(&got.client)
        );
        assert_eq!(mode(&local), 0o755);
        assert_eq!(
            installed(&f, false, true).unwrap().local_bin,
            LocalBin::Kept
        );
        std::fs::remove_file(&local).unwrap();
        std::fs::write(&local, b"the owner's own").unwrap();
        assert_eq!(
            installed(&f, false, true).unwrap().local_bin,
            LocalBin::Other
        );
        assert_eq!(std::fs::read(&local).unwrap(), b"the owner's own");
        no_temporaries(&f);
    }

    /// Review round 1: a folder of the client's tree that is a link — the client's own `<sha12>`,
    /// `bin`, the tree itself — is refused before anything is removed through it, so a file it
    /// points at survives (a damaged client there, a launcher there), and nothing outside is
    /// trusted either.
    #[test]
    fn ss5_no_removal_through_a_linked_folder() {
        let remote_of = |f: &Fixture| format!("{}/{REMOTE_DIR}", f.home);
        for linked in ["sha12", "bin", "remote"] {
            let f = fixture();
            let remote = remote_of(&f);
            std::fs::create_dir_all(&remote).unwrap();
            let outside = f.staging.parent().unwrap().join("outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("sopen"), b"unrelated").unwrap();
            let at = match linked {
                "sha12" => format!("{remote}/{}", client().sha12()),
                "bin" => format!("{remote}/bin"),
                _ => {
                    std::fs::remove_dir(&remote).unwrap();
                    remote.clone()
                }
            };
            std::os::unix::fs::symlink(&outside, &at).unwrap();
            let got = installed(&f, false, false);
            assert!(got.is_err(), "{linked}: {got:?}");
            assert_eq!(
                std::fs::read(outside.join("sopen")).unwrap(),
                b"unrelated",
                "{linked}"
            );
            let entries: Vec<_> = std::fs::read_dir(&outside)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(
                entries.len(),
                1,
                "{linked}: nothing written outside: {entries:?}"
            );
        }
    }

    /// The client's tree must be this account's: a folder of another owner is refused.
    #[test]
    fn ss5_the_tree_is_ours() {
        let f = fixture();
        let uid = unsafe { libc::geteuid() };
        let got = install(
            &mut LocalFs::new(),
            &f.home,
            client(),
            false,
            false,
            uid + 1,
            &f.staging,
            &mut counter(),
        );
        assert!(got.is_err(), "{got:?}");
    }

    /// Something not ours at `~/.local/bin/sopen` is kept, and said (the first line's PATH hint).
    #[test]
    fn ss5_another_files_local_bin_is_said() {
        let f = fixture();
        let local = format!("{}/.local/bin/sopen", f.home);
        std::fs::create_dir_all(format!("{}/.local/bin", f.home)).unwrap();
        std::fs::write(&local, b"the owner's own").unwrap();
        assert_eq!(
            installed(&f, false, true).unwrap().local_bin,
            LocalBin::Other
        );
        std::fs::remove_file(&local).unwrap();
        assert_eq!(
            installed(&f, false, true).unwrap().local_bin,
            LocalBin::Created
        );
        assert_eq!(
            installed(&f, false, true).unwrap().local_bin,
            LocalBin::Kept
        );
    }

    /// Temporaries a killed install left on B (`.tmp-*`) and here (`remote-client-*.tmp`), older
    /// than a day, go with the next install; younger ones stay (another install may be writing).
    #[test]
    fn ss5_old_temporaries_go() {
        let f = fixture();
        let remote = format!("{}/{REMOTE_DIR}", f.home);
        std::fs::create_dir_all(&remote).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400);
        let make = |path: std::path::PathBuf, aged: bool| {
            std::fs::write(&path, b"left").unwrap();
            if aged {
                std::fs::File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_modified(old)
                    .unwrap();
            }
            path
        };
        let stale_b = make(Path::new(&remote).join(".tmp-00000000000000ff"), true);
        let fresh_b = make(Path::new(&remote).join(".tmp-00000000000000fe"), false);
        let stale_a = make(f.staging.join("remote-client-00000000000000ff.tmp"), true);
        let fresh_a = make(f.staging.join("remote-client-00000000000000fe.tmp"), false);
        installed(&f, false, false).unwrap();
        assert!(!stale_b.exists() && !stale_a.exists());
        assert!(fresh_b.exists() && fresh_a.exists());
    }

    /// 16 §3.3: the first run folder that fits and checks; a link, a folder open to others or
    /// one too long for a socket is passed over.
    #[test]
    fn the_run_folder_is_the_first_that_checks() {
        use std::os::unix::fs::DirBuilderExt;
        let f = fixture();
        let mut fs = LocalFs::new();
        let uid = unsafe { libc::geteuid() };
        let runtime = format!("{}/run", f.home);
        std::fs::create_dir_all(&runtime).unwrap();
        // Open to others: refused, so `~/.sopen/run` (made, with its parent).
        let private = |mode: u32| {
            let _ = std::fs::remove_dir(format!("{runtime}/sopen"));
            std::fs::DirBuilder::new()
                .mode(mode)
                .create(format!("{runtime}/sopen"))
                .unwrap();
        };
        private(0o750);
        let home_run = format!("{}/.sopen/run", f.home);
        if session::socket_fits(Path::new(&home_run)) {
            assert_eq!(
                run_dir(&mut fs, Some(&runtime), &f.home, uid).as_deref(),
                Some(home_run.as_str())
            );
            assert_eq!(mode(&home_run), 0o700);
            assert_eq!(mode(&format!("{}/.sopen", f.home)), 0o700);
        }
        // A private one comes first.
        private(0o700);
        if session::socket_fits(Path::new(&format!("{runtime}/sopen"))) {
            assert_eq!(
                run_dir(&mut fs, Some(&runtime), &f.home, uid),
                Some(format!("{runtime}/sopen"))
            );
            // Another uid's: refused.
            assert_ne!(
                run_dir(&mut fs, Some(&runtime), &f.home, uid + 1),
                Some(format!("{runtime}/sopen"))
            );
        }
        // A link is never one.
        let linked = format!("{}/linked", f.home);
        std::fs::create_dir_all(format!("{linked}-real/sopen")).unwrap();
        std::os::unix::fs::symlink(format!("{linked}-real/sopen"), format!("{linked}/sopen"))
            .or_else(|_| {
                std::fs::create_dir_all(&linked)?;
                std::os::unix::fs::symlink(
                    format!("{linked}-real/sopen"),
                    format!("{linked}/sopen"),
                )
            })
            .unwrap();
        assert_ne!(
            run_dir(&mut fs, Some(&linked), &f.home, uid),
            Some(format!("{linked}/sopen"))
        );
        let _ = fs.stat(&f.home);
    }
}
