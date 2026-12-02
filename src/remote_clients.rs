//! The clients a `sopen B` session puts on B (`.prd/16-sopen-ssh.md` §5), carried inside this
//! binary: build.rs embeds the four `.github/workflows/clients.yml` builds when
//! `SOPEN_REMOTE_CLIENTS_DIR` names their folder at build time, each with its SHA-256
//! (`include_bytes!` through `OUT_DIR`). A build without them carries none: [`remote_client`]
//! answers `None`, and `sopen B` says [`NO_CLIENT`] and runs a plain session. Nothing in this
//! (`origin::login`) reads it.

/// What `sopen B` says when this build carries no client for B.
pub const NO_CLIENT: &str = "this build carries no remote client";

/// The marker only the app carries, in one piece (`#[used]`, and [`keep_in_binary`] reads it
/// through `black_box`, so the optimiser can neither drop it nor fold it). The client on B takes a file
/// holding its own marker but not this one for a client, never a real sopen (16 §3.2); the app
/// holds both, since it embeds the clients. The client puts the same bytes together only at run
/// time (`origin_proto::session::app_marker`), so it never holds them itself.
#[used]
pub static APP_MARKER: [u8; 75] =
    *b"sopen-app: the sopen application itself, a real sopen to its remote clients";

// `static CLIENTS: &[(os, arch, bytes, sha256)]`, written by build.rs.
include!(concat!(env!("OUT_DIR"), "/remote_clients.rs"));

/// Keeps the app's marker and the embedded clients in the binary; `main` calls it first. Nothing
/// reads them before `sopen B` does (SS-wrap), and a linker drops what nothing reads — a build
/// with `SOPEN_REMOTE_CLIENTS_DIR` would otherwise ship without its clients.
pub fn keep_in_binary() {
    std::hint::black_box((&APP_MARKER, CLIENTS));
}

/// Whether this build carries the clients at all (`SOPEN_REMOTE_CLIENTS_DIR` at build time).
pub fn carries_clients() -> bool {
    !CLIENTS.is_empty()
}

/// The client for B's `uname -s` and `uname -m` (16 §3.2's probe), with its SHA-256.
pub fn remote_client(os: &str, arch: &str) -> Option<(&'static [u8], [u8; 32])> {
    let (os, arch) = platform(os, arch)?;
    CLIENTS
        .iter()
        .find(|(o, a, ..)| *o == os && *a == arch)
        .map(|&(_, _, bytes, sha256)| (bytes, sha256))
}

/// `uname -s` and `uname -m` as build.rs names the clients: Linux on x86_64 and aarch64 (which
/// some systems call arm64), macOS (`Darwin`) on arm64 and x86_64.
fn platform(os: &str, arch: &str) -> Option<(&'static str, &'static str)> {
    match (os, arch) {
        ("Linux", "x86_64" | "amd64") => Some(("linux", "x86_64")),
        ("Linux", "aarch64" | "arm64") => Some(("linux", "aarch64")),
        ("Darwin", "arm64" | "aarch64") => Some(("macos", "aarch64")),
        ("Darwin", "x86_64") => Some(("macos", "x86_64")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    /// The client looks for exactly these bytes.
    #[test]
    fn the_app_marker_is_the_one_the_client_looks_for() {
        assert_eq!(
            APP_MARKER.as_slice(),
            origin_proto::session::app_marker().as_slice()
        );
    }

    /// What B's probe may answer, and the file build.rs takes it from.
    const PROBED: [(&str, &str, &str); 6] = [
        ("Linux", "x86_64", "client-linux-x86_64"),
        ("Linux", "amd64", "client-linux-x86_64"),
        ("Linux", "aarch64", "client-linux-aarch64"),
        ("Linux", "arm64", "client-linux-aarch64"),
        ("Darwin", "arm64", "client-macos-aarch64"),
        ("Darwin", "x86_64", "client-macos-x86_64"),
    ];

    /// A build with `SOPEN_REMOTE_CLIENTS_DIR` (CI's embedding lane, and the publish builds)
    /// carries exactly that folder's files and their SHA-256; a build without it carries none.
    #[test]
    fn the_embedded_clients_are_the_build_folders_files() {
        match option_env!("SOPEN_REMOTE_CLIENTS_DIR").filter(|dir| !dir.is_empty()) {
            None => {
                for (os, arch, _) in PROBED {
                    assert_eq!(remote_client(os, arch), None, "{os} {arch}");
                }
            }
            Some(dir) => {
                for (os, arch, file) in PROBED {
                    let (bytes, sha256) = remote_client(os, arch)
                        .unwrap_or_else(|| panic!("{os} {arch}: no client embedded"));
                    let on_disk = std::fs::read(std::path::Path::new(dir).join(file)).unwrap();
                    assert_eq!(bytes, on_disk.as_slice(), "{os} {arch}");
                    assert_eq!(
                        sha256.as_slice(),
                        Sha256::digest(&on_disk).as_slice(),
                        "{os} {arch}"
                    );
                }
            }
        }
        for (os, arch) in [
            ("FreeBSD", "amd64"),
            ("Linux", "riscv64"),
            ("Linux", "armv7l"),
            ("Darwin", "i386"),
            ("linux", "x86_64"),
        ] {
            assert_eq!(remote_client(os, arch), None, "{os} {arch}");
        }
    }
}
