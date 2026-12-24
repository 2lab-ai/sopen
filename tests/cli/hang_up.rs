//! F-hangup-spin (`.prd/10-tui.md` T19): `sopen --tui` always ends when its terminal is gone, also
//! when that happens between its look at the input and crossterm's read of it, which then never
//! came back.

use super::*;
use std::io::{Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::process::CommandExt as _;

/// The terminal goes at that very moment — with its SIGHUP, with SIGTERM before it, with SIGHUP
/// ignored as under `nohup` — and the run ends as for the signal, to its own end: what follows the
/// terminal's loop, the usage line last, is done.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "SOPEN_TEST_HOLD_POLL is read by a debug build only"
)]
fn a_terminal_gone_under_crossterms_read_ends_the_run() {
    for (signal, ignored, code) in [
        (None, false, 128 + libc::SIGHUP),
        (Some(libc::SIGTERM), false, 128 + libc::SIGTERM),
        (None, true, 128 + libc::SIGHUP),
    ] {
        let home = tempfile::tempdir().unwrap();
        let hold = home.path().join("hold");
        let mut cmd = sopen_command(home.path());
        cmd.args(["--here", "--tui"])
            .arg(home.path())
            .env("SOPEN_TEST_HOLD_POLL", &hold);
        if ignored {
            // SAFETY: signal(2) alone, async-signal-safe, between fork and exec.
            unsafe {
                cmd.pre_exec(|| {
                    libc::signal(libc::SIGHUP, libc::SIG_IGN);
                    Ok(())
                });
            }
        }
        let (mut child, master) = started_on_a_terminal((100, 30), cmd, true);
        // SAFETY: fcntl(2) on the descriptor this test owns: its reads wait for nothing.
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
        let mut terminal = std::fs::File::from(master);
        // The start's questions answered at once (DA1), then its first screen; what it writes is
        // read all along, or it would wait to write more.
        terminal.write_all(b"\x1b[?62c").unwrap();
        let (mut shown, mut some) = (Vec::new(), [0; 4096]);
        let until = std::time::Instant::now() + HANG_GUARD;
        while !hold.with_extension("held").exists() {
            let said = text(&shown);
            if std::time::Instant::now() > until {
                let now = child.0.as_mut().unwrap().try_wait().unwrap();
                panic!("never held; ended: {now:?} (`None`: it still runs); printed: {said:?}");
            }
            match terminal.read(&mut some) {
                Ok(n) => shown.extend_from_slice(&some[..n]),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
            if !hold.exists() && said.contains("Help") {
                std::fs::write(&hold, "").unwrap();
            }
        }
        if let Some(signal) = signal {
            let pid = child.0.as_ref().unwrap().id();
            // SAFETY: a plain kill(2) on the sopen this test started.
            unsafe { libc::kill(pid as libc::pid_t, signal) };
        }
        drop(terminal);
        std::fs::remove_file(&hold).unwrap();
        let ended = ended(&mut child).code();
        // SIGTERM and the terminal's own SIGHUP may be there at once, and SIGHUP is taken first.
        let codes = [Some(code), signal.map(|_| 128 + libc::SIGHUP)];
        assert!(codes.contains(&ended), "{signal:?} {ignored}: {ended:?}");
        assert!(
            home.path().join("state/usage.jsonl").exists(),
            "its own end, to the last line"
        );
    }
}
