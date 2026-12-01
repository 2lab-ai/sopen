//! Links sherpa-onnx's C API statically for `sopen stems` (spec §7a) when the `stems` feature is
//! on (the default): the prebuilt static archive of sherpa-onnx v2.0.2 for the *target* (not
//! the host — the x86_64 macOS binary is built on an arm64 runner), downloaded once into
//! `OUT_DIR` and checked against its pinned SHA-256 before it is unpacked. ONNX Runtime comes in
//! the same archive. `SHERPA_ONNX_LIB_DIR` names an already extracted `lib/` instead (offline
//! builds; not checked). The link directives are sherpa-onnx-sys's own (its build.rs,
//! `emit_static_link_directives`).

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = "2.0.2";

/// `(target os, target arch, the release's platform name, SHA-256 of
/// sherpa-onnx-v<VERSION>-<platform>-static-lib.tar.bz2)`.
const ARCHIVES: [(&str, &str, &str, &str); 4] = [
    (
        "macos",
        "aarch64",
        "osx-arm64",
        "3e770a0062e9d0b7c16ca81c15098f08188540906a82a0f213ce3d8ee34b659c",
    ),
    (
        "macos",
        "x86_64",
        "osx-x64",
        "2515789c0013fab2d1f080430dc098137112a5ec4dcf63a5619be6c0adf0189d",
    ),
    (
        "linux",
        "x86_64",
        "linux-x64",
        "082743c80ec9d3fd739df174b9e46ab08ac77c9f57a1d2b09977a7fd5324727d",
    ),
    (
        "linux",
        "aarch64",
        "linux-aarch64",
        "c2ff3464e4065b4e04a0cdbc00f43f4e44405d6c3ea4e4023f4a4e069645e3fb",
    ),
];

/// The archive's libraries, in link order (sherpa-onnx-sys's `SHERPA_ONNX_STATIC_LIBS`). The
/// linker takes from each only what source separation reaches.
const LIBS: [&str; 13] = [
    "sherpa-onnx-c-api",
    "sherpa-onnx-core",
    "kaldi-hmm-gmm-core",
    "kaldi-native-io-core",
    "kaldi-decoder-core",
    "sherpa-onnx-kaldifst-core",
    "sherpa-onnx-fstfar",
    "sherpa-onnx-fst",
    "kaldi-native-fbank-core",
    "kissfft-float",
    "onnxruntime",
    "ssentencepiece_core",
    "utf8proc",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Before the `stems` return: every build needs the table `src/remote_clients.rs` includes.
    remote_clients();
    println!("cargo:rerun-if-env-changed=SHERPA_ONNX_LIB_DIR");
    if std::env::var_os("CARGO_FEATURE_STEMS").is_none() {
        return;
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let lib_dir = match std::env::var_os("SHERPA_ONNX_LIB_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => fetch(&os, &arch).unwrap_or_else(|e| fail(&e)),
    };
    if let Some(missing) = missing(&lib_dir) {
        fail(&format!("{} is missing", missing.display()));
    }
    // The archives themselves: one replaced in SHERPA_ONNX_LIB_DIR (or removed from OUT_DIR)
    // runs this again and relinks, rather than leaving the binary on the old one.
    for lib in LIBS {
        println!(
            "cargo:rerun-if-changed={}",
            lib_dir.join(format!("lib{lib}.a")).display()
        );
    }
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    for lib in LIBS {
        println!("cargo:rustc-link-lib=static={lib}");
    }
    match os.as_str() {
        "linux" => {
            for lib in ["stdc++", "m", "pthread", "dl"] {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        }
        "macos" => {
            println!("cargo:rustc-link-lib=dylib=c++");
            println!("cargo:rustc-link-lib=framework=Foundation");
        }
        _ => {}
    }
}

/// The clients `sopen B` puts on B (`.prd/16-sopen-ssh.md` §5), `(os, arch)`: each the file
/// `client-<os>-<arch>` in `SOPEN_REMOTE_CLIENTS_DIR`, as `.github/workflows/clients.yml` names
/// them.
const REMOTE_CLIENTS: [(&str, &str); 4] = [
    ("linux", "x86_64"),
    ("linux", "aarch64"),
    ("macos", "aarch64"),
    ("macos", "x86_64"),
];

/// `OUT_DIR/remote_clients.rs`, the table `src/remote_clients.rs` includes: with
/// `SOPEN_REMOTE_CLIENTS_DIR`, every client copied into `OUT_DIR` (`include_bytes!` from there)
/// with its SHA-256 — all four, or the build fails, so a publish never ships without one; without
/// it, an empty table.
fn remote_clients() {
    println!("cargo:rerun-if-env-changed=SOPEN_REMOTE_CLIENTS_DIR");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let copies = out.join("remote-clients");
    match std::fs::remove_dir_all(&copies) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            panic!("cannot remove {}: {e}", copies.display())
        }
        _ => {}
    }
    let mut table = String::from("static CLIENTS: &[(&str, &str, &[u8], [u8; 32])] = &[\n");
    let dir = std::env::var_os("SOPEN_REMOTE_CLIENTS_DIR").filter(|d| !d.is_empty());
    if let Some(dir) = dir.map(PathBuf::from) {
        let all = REMOTE_CLIENTS.map(|(os, arch)| format!("client-{os}-{arch}"));
        std::fs::create_dir_all(&copies).unwrap_or_else(|e| panic!("{}: {e}", copies.display()));
        for (os, arch) in REMOTE_CLIENTS {
            let name = format!("client-{os}-{arch}");
            let from = dir.join(&name);
            println!("cargo:rerun-if-changed={}", from.display());
            let bytes = std::fs::read(&from).unwrap_or_else(|e| {
                let all = all.join(", ");
                panic!("SOPEN_REMOTE_CLIENTS_DIR: {}: {e} (a build with the clients has all four: {all})", from.display())
            });
            if bytes.is_empty() {
                panic!("SOPEN_REMOTE_CLIENTS_DIR: {} is empty", from.display());
            }
            std::fs::write(copies.join(&name), &bytes)
                .unwrap_or_else(|e| panic!("{}: {e}", copies.join(&name).display()));
            let sha256: Vec<String> = Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:#04x}"))
                .collect();
            table.push_str(&format!(
                "    ({os:?}, {arch:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \
                 \"/remote-clients/{name}\")), [{}]),\n",
                sha256.join(", ")
            ));
        }
    }
    table.push_str("];\n");
    std::fs::write(out.join("remote_clients.rs"), table)
        .unwrap_or_else(|e| panic!("{}: {e}", out.join("remote_clients.rs").display()));
}

fn fail(why: &str) -> ! {
    panic!(
        "sopen's `stems` feature (voice / music separation) links sherpa-onnx v{VERSION}: {why}. \
         For an offline build set SHERPA_ONNX_LIB_DIR to an extracted archive's lib/ \
         (https://github.com/k2-fsa/sherpa-onnx/releases/tag/v{VERSION}, \
         sherpa-onnx-v{VERSION}-<platform>-static-lib.tar.bz2); or build without it: \
         cargo build --no-default-features"
    )
}

/// The first of [`LIBS`] that `dir` does not have.
fn missing(dir: &Path) -> Option<PathBuf> {
    LIBS.iter()
        .map(|lib| dir.join(format!("lib{lib}.a")))
        .find(|file| !file.is_file())
}

/// The extracted `lib/` for this target under `OUT_DIR`, downloaded and checked first when it
/// is not there yet. The stamp (the archive's SHA-256) says an extraction is complete: it is
/// removed before anything in the extraction changes and written only once a new one has every
/// library, so an extraction cut short — or one that lost a file — is never trusted.
fn fetch(os: &str, arch: &str) -> Result<PathBuf, String> {
    let (platform, sha) = ARCHIVES
        .iter()
        .find(|(o, a, _, _)| *o == os && *a == arch)
        .map(|(_, _, platform, sha)| (*platform, *sha))
        .ok_or_else(|| format!("no prebuilt archive for {os}/{arch}"))?;
    let out = PathBuf::from(std::env::var("OUT_DIR").map_err(|e| format!("OUT_DIR: {e}"))?);
    let stem = format!("sherpa-onnx-v{VERSION}-{platform}-static-lib");
    let lib_dir = out.join(&stem).join("lib");
    let stamp = out.join(format!("{stem}.sha256"));
    if std::fs::read_to_string(&stamp).is_ok_and(|s| s.trim() == sha) && missing(&lib_dir).is_none()
    {
        return Ok(lib_dir);
    }
    match std::fs::remove_file(&stamp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("cannot remove {}: {e}", stamp.display()))
        }
        _ => {}
    }
    let archive = out.join(format!("{stem}.tar.bz2"));
    let url = format!(
        "https://github.com/k2-fsa/sherpa-onnx/releases/download/v{VERSION}/{stem}.tar.bz2"
    );
    let part = out.join(format!("{stem}.tar.bz2.part"));
    run(Command::new("curl")
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--retry",
            "3",
            "--connect-timeout",
            "30",
        ])
        .arg("-o")
        .arg(&part)
        .arg(&url))
    .map_err(|e| format!("download of {url} failed: {e}"))?;
    let got = sha256(&part)?;
    if got != sha {
        let _ = std::fs::remove_file(&part);
        return Err(format!("{url} has SHA-256 {got}, not the pinned {sha}"));
    }
    std::fs::rename(&part, &archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    match std::fs::remove_dir_all(out.join(&stem)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("cannot remove {}: {e}", out.join(&stem).display()))
        }
        _ => {}
    }
    run(Command::new("tar")
        .arg("-xjf")
        .arg(&archive)
        .arg("-C")
        .arg(&out))
    .map_err(|e| format!("cannot unpack {}: {e}", archive.display()))?;
    let _ = std::fs::remove_file(&archive);
    if let Some(gone) = missing(&lib_dir) {
        return Err(format!("{url} unpacked without {}", gone.display()));
    }
    let fresh = out.join(format!("{stem}.sha256.part"));
    std::fs::write(&fresh, sha)
        .and_then(|()| std::fs::rename(&fresh, &stamp))
        .map_err(|e| format!("{}: {e}", stamp.display()))?;
    Ok(lib_dir)
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let status = cmd.status().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(status.to_string())
    }
}

fn sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
