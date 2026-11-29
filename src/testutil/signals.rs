//! [`default_signals`], the one way a test's child starts with the default disposition of the
//! signals the test sends it. `src/testutil.rs` has it as a module; `tests/cli.rs`, which has no
//! `testutil`, includes this file by its path (as it does `stub.rs`).

use std::process::Command;

/// `cmd`'s child starts with the default disposition of each of `signals`. An ignored signal is
/// handed on across exec, and sopen keeps one that was ignored when it started ignored (a job
/// under `nohup`, or in the background of a shell without job control): a test runner started in
/// the background of a non-interactive shell ignores SIGINT, and its sopen would survive the
/// Ctrl-C a test sends it. Put back in the child only then: a `pre_exec` makes the spawn a fork,
/// whose child holds a copy of every descriptor of this process until its exec — other tests'
/// journal locks among them.
pub fn default_signals(cmd: &mut Command, signals: &[libc::c_int]) {
    use std::os::unix::process::CommandExt as _;
    if !ignored(signals) {
        return;
    }
    let signals = signals.to_vec();
    // SAFETY: only `signal`, async-signal-safe, between fork and exec (the list is read, never
    // allocated, there).
    unsafe {
        cmd.pre_exec(move || {
            for &signal in &signals {
                libc::signal(signal, libc::SIG_DFL);
            }
            Ok(())
        });
    }
}

/// Whether this process ignores any of `signals` (a child would start ignoring it too).
pub fn ignored(signals: &[libc::c_int]) -> bool {
    signals.iter().any(|&signal| {
        // SAFETY: a null new action only reads the current one into `old`.
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &mut old) == 0
                && old.sa_sigaction == libc::SIG_IGN
        }
    })
}
