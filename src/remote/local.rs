//! [`RemoteFs`] on the local disk: local targets, and the implementation every test runs against.

mod ops;
mod patch;
mod trash;
mod treefs;

use super::{CreateError, Created, Entry, Hashing, Like, RemoteFs, Stat, Uploaded};
use anyhow::{anyhow, Context, Result};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

#[derive(Debug, Default)]
pub struct LocalFs;

impl LocalFs {
    pub fn new() -> Self {
        Self
    }

    /// The bytes free to this user on the filesystem holding `path` (`statvfs`), by the path's
    /// bytes as they are — a name that is not UTF-8 too; `None` when it cannot be read.
    #[allow(clippy::unnecessary_cast)] // the field types differ between macOS and Linux
    pub fn free_space_at(path: &Path) -> Option<u64> {
        use std::os::unix::ffi::OsStrExt as _;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: an all-zero statvfs is a valid value to be overwritten.
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a NUL-terminated path and `st` a valid place for the result.
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    }
}

/// What the exchange (or the rename that does not replace) answers where it is not offered (12 §9.1): an older kernel or a seccomp
/// filter (`ENOSYS`), a filesystem without it (`EINVAL`, `ENOTSUP`, `EOPNOTSUPP`).
const NOT_OFFERED: [i32; 4] = [libc::ENOSYS, libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP];

/// What a rename with a flag does: swap the two names, or move without replacing.
#[derive(Clone, Copy)]
enum How {
    Swap,
    NoReplace,
}

#[cfg(target_os = "macos")]
fn rename_how(a: &std::ffi::CStr, b: &std::ffi::CStr, how: How) -> std::io::Result<()> {
    let flags = match how {
        How::Swap => libc::RENAME_SWAP,
        How::NoReplace => libc::RENAME_EXCL,
    };
    // SAFETY: two NUL-terminated paths that outlive the call.
    match unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), flags) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(target_os = "linux")]
fn rename_how(a: &std::ffi::CStr, b: &std::ffi::CStr, how: How) -> std::io::Result<()> {
    let flags = match how {
        How::Swap => libc::RENAME_EXCHANGE,
        How::NoReplace => libc::RENAME_NOREPLACE,
    };
    // The system call itself, so a C library without its wrapper still renames; a kernel
    // without it answers ENOSYS.
    // SAFETY: two NUL-terminated paths that outlive the call, relative to the working folder.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            flags,
        )
    };
    match rc {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn rename_how(_: &std::ffi::CStr, _: &std::ffi::CStr, _: How) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(libc::ENOSYS))
}

fn c_path(p: &str) -> Result<std::ffi::CString> {
    std::ffi::CString::new(p).with_context(|| format!("{p}: a path with a NUL byte"))
}

pub(crate) fn stat_of(meta: &fs::Metadata) -> Stat {
    Stat {
        is_dir: meta.is_dir(),
        is_file: meta.is_file(),
        is_symlink: meta.file_type().is_symlink(),
        is_socket: std::os::unix::fs::FileTypeExt::is_socket(&meta.file_type()),
        size: meta.len(),
        mtime: meta.modified().unwrap_or(std::time::UNIX_EPOCH),
        mode: meta.permissions().mode() & 0o7777,
        uid: Some(meta.uid()),
        gid: Some(meta.gid()),
        missing: None,
        sha256: None,
    }
}

fn stat_with(path: &str, meta: std::io::Result<fs::Metadata>) -> Result<Option<Stat>> {
    match meta {
        Ok(meta) => Ok(Some(stat_of(&meta))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot stat {path}")),
    }
}

impl RemoteFs for LocalFs {
    fn stat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        stat_with(path, fs::metadata(path))
    }

    fn lstat_opt(&mut self, path: &str) -> Result<Option<Stat>> {
        stat_with(path, fs::symlink_metadata(path))
    }

    fn realpath(&mut self, path: &str) -> Result<String> {
        let expanded = match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                let home = std::env::var("HOME").context("HOME is not set")?;
                format!("{home}{rest}")
            }
            _ if path.is_empty() => ".".to_string(),
            _ => path.to_string(),
        };
        let abs = fs::canonicalize(&expanded)
            .with_context(|| format!("{path}: no such file or directory"))?;
        abs.into_os_string()
            .into_string()
            .map_err(|p| anyhow!("{}: path is not valid UTF-8", p.to_string_lossy()))
    }

    fn read_head(&mut self, path: &str, max: usize) -> Result<Vec<u8>> {
        let file = fs::File::open(path).with_context(|| format!("cannot open {path}"))?;
        let mut buf = Vec::with_capacity(max);
        file.take(max as u64)
            .read_to_end(&mut buf)
            .with_context(|| format!("cannot read {path}"))?;
        Ok(buf)
    }

    fn list_dir(&mut self, path: &str) -> Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(path).with_context(|| format!("cannot list {path}"))? {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }

    /// One `read_dir`, then an `lstat` per name (a local call, not a round trip), by the
    /// name's own bytes; a link is followed only to say what it points at.
    fn list_entries(&mut self, path: &str) -> Result<Vec<Entry>> {
        let mut listed = Vec::new();
        for item in fs::read_dir(path).with_context(|| format!("cannot list {path}"))? {
            let item = item.with_context(|| format!("cannot list {path}"))?;
            listed.push((item.file_name(), None));
        }
        let dir = Path::new(path);
        Ok(super::entries_from(listed, &mut |name, follow| {
            let full = dir.join(name);
            let meta = if follow {
                fs::metadata(&full)
            } else {
                fs::symlink_metadata(&full)
            };
            match meta {
                Ok(meta) => Ok(Some(stat_of(&meta))),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e).with_context(|| format!("cannot stat {}", full.display())),
            }
        }))
    }

    fn free_space(&mut self, path: &str) -> Option<u64> {
        LocalFs::free_space_at(Path::new(path))
    }

    fn read_to(
        &mut self,
        path: &str,
        out: &mut dyn Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        let mut file = fs::File::open(path).with_context(|| format!("cannot open {path}"))?;
        let mut buf = vec![0u8; 1 << 20];
        let mut done = 0u64;
        loop {
            let n = file
                .read(&mut buf)
                .with_context(|| format!("cannot read {path}"))?;
            if n == 0 {
                return Ok(done);
            }
            out.write_all(&buf[..n])?;
            done += n as u64;
            progress(done);
        }
    }

    fn create_from(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
    ) -> std::result::Result<Uploaded, CreateError> {
        self.create_from_stoppable(local, path, like, &|| false)
    }

    fn create_from_stoppable(
        &mut self,
        local: &Path,
        path: &str,
        like: Option<Like>,
        stop: &dyn Fn() -> bool,
    ) -> std::result::Result<Uploaded, CreateError> {
        let mut src = fs::File::open(local)
            .with_context(|| format!("cannot open {}", local.display()))
            .map_err(|e| CreateError::new(Created::No, e))?;
        // A brand-new file gets 0666 minus the umask, as `cp` would; a temp that stands in for an
        // existing file starts private and takes that file's owner and permission bits through
        // handle-based metadata updates on the open file, never by path: the owner, then the
        // permission bits without set-id bits before the content, then the full mode restored
        // after the content, so set-id bits are applied last.
        let dst = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if like.is_some() { 0o600 } else { 0o666 })
            .open(path)
            .with_context(|| format!("cannot create {path}"))
            .map_err(|e| CreateError::new(Created::No, e))?;
        let mut fill = || -> Result<Uploaded> {
            let set_mode = |mode: u32| {
                dst.set_permissions(fs::Permissions::from_mode(mode))
                    .with_context(|| format!("cannot set mode on {path}"))
            };
            if let Some(like) = like {
                // A refused owner change is not fatal here: the caller checks the result (a
                // mismatch refuses the save; an owner that was already right passes).
                if let Err(e) = std::os::unix::fs::fchown(&dst, Some(like.uid), Some(like.gid)) {
                    crate::debug!("fchown {path}: {e}");
                }
                set_mode(like.mode & 0o777)?;
            }
            let mut out = Hashing::new(&dst);
            let mut buf = vec![0u8; 256 << 10];
            loop {
                if stop() {
                    return Err(anyhow!(super::Cancelled));
                }
                let n = match src.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => {
                        return Err(e).with_context(|| format!("cannot read {}", local.display()))
                    }
                };
                out.write_all(&buf[..n])
                    .with_context(|| format!("cannot write {path}"))?;
            }
            let written = out.finish();
            if let Some(like) = like {
                set_mode(like.mode)?;
            }
            dst.sync_all()
                .with_context(|| format!("cannot sync {path}"))?;
            Ok(written)
        };
        fill().map_err(|e| CreateError::new(Created::Yes, e))
    }

    fn set_mode(&mut self, path: &str, mode: u32) -> Result<()> {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .with_context(|| format!("cannot set mode on {path}"))
    }

    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        fs::rename(from, to).with_context(|| format!("cannot rename {from} to {to}"))
    }

    fn link_new(&mut self, from: &str, to: &str) -> Result<()> {
        fs::hard_link(from, to).with_context(|| format!("cannot link {from} to {to}"))
    }

    /// 12 §9.1: one call that swaps the two names, so the target is never missing and the file
    /// it displaced stays at hand to be checked.
    fn exchange(&mut self, a: &str, b: &str) -> Result<()> {
        match rename_how(&c_path(a)?, &c_path(b)?, How::Swap) {
            Ok(()) => Ok(()),
            Err(e) => {
                let what = format!("cannot exchange {a} and {b}");
                match e.raw_os_error() {
                    Some(n) if NOT_OFFERED.contains(&n) => {
                        Err(anyhow::Error::new(super::NoExchange(n)).context(what))
                    }
                    _ => Err(e).context(what),
                }
            }
        }
    }

    fn file_id(&mut self, path: &str) -> Result<Option<(super::FileId, u64)>> {
        match fs::symlink_metadata(path) {
            Ok(m) => Ok(Some((
                super::FileId {
                    dev: m.dev(),
                    ino: m.ino(),
                },
                m.nlink(),
            ))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("cannot stat {path}")),
        }
    }

    /// One call that refuses an existing `to` (`RENAME_EXCL`, `RENAME_NOREPLACE`); where the
    /// filesystem has no such rename, a hard link (which refuses one too), then `from` removed.
    fn move_new(&mut self, from: &str, to: &str) -> Result<()> {
        let what = || format!("cannot move {from} to {to}");
        match rename_how(&c_path(from)?, &c_path(to)?, How::NoReplace) {
            Ok(()) => Ok(()),
            Err(e) if e.raw_os_error().is_some_and(|n| NOT_OFFERED.contains(&n)) => {
                fs::hard_link(from, to).with_context(what)?;
                if let Err(e) = fs::remove_file(from) {
                    crate::debug!("{from} stays beside {to}: {e}");
                }
                Ok(())
            }
            Err(e) => Err(e).with_context(what),
        }
    }

    fn sync_dir(&mut self, dir: &str) -> Result<()> {
        fs::File::open(dir)
            .and_then(|d| d.sync_all())
            .with_context(|| format!("cannot make the folder {dir} durable"))
    }

    fn remove(&mut self, path: &str) -> Result<()> {
        fs::remove_file(path).with_context(|| format!("cannot remove {path}"))
    }

    fn patcher(&mut self) -> Option<&mut dyn super::patch::PatchFs> {
        Some(self)
    }

    /// Tests only (06 §2): outside them a local file never gets a stream, so the default
    /// ("does not stream") stands.
    #[cfg(test)]
    fn into_ranged(
        self: Box<Self>,
        path: &str,
    ) -> std::result::Result<Box<dyn super::Ranged>, super::Refused> {
        match super::ranged::local(path) {
            Ok(r) => Ok(Box::new(r)),
            Err(error) => Err(super::Refused { conn: self, error }),
        }
    }
}
