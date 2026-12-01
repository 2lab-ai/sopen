//! The one libc call std has no wrapper for. Std links libc already, so this declares it rather
//! than adding the `libc` crate (16 §5: std only).

extern "C" {
    fn getuid() -> u32;
}

/// This process's real user id (`uid_t` is a `u32` on Linux and macOS).
pub fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { getuid() }
}
