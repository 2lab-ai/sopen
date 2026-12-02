//! The libc calls std has no wrapper for. Std links libc already, so this declares them rather
//! than adding the `libc` crate (16 §5: std only).

extern "C" {
    fn getuid() -> u32;
    fn kill(pid: i32, signal: i32) -> i32;
}

/// `ESRCH`, "no such process" (3 on Linux and macOS).
const ESRCH: i32 = 3;

/// This process's real user id (`uid_t` is a `u32` on Linux and macOS).
pub fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { getuid() }
}

/// No process has id `pid` (`kill(pid, 0)` says ESRCH). An id that is not a single process's
/// (0, or past `pid_t`) is never called gone.
pub fn process_is_gone(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 sends nothing; it only asks whether the process exists.
    let sent = unsafe { kill(pid, 0) };
    sent != 0 && std::io::Error::last_os_error().raw_os_error() == Some(ESRCH)
}
