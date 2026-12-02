//! The paths B may send (16 §7): absolute, UTF-8 (a JSON string is), at most
//! [`MAX_PATH_BYTES`](crate::MAX_PATH_BYTES) bytes, no NUL, no control character (C0, DEL, C1), no
//! bidi control of 11 §7's list, no `..` component, not `//` first (`B://host/x` reads as an
//! address on A). And the label A gives itself, which B prints.

use crate::MAX_PATH_BYTES;
use std::fmt;

/// Why a path is refused; [`fmt::Display`] is the end of A's fixed sentence (`file N …`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    NotAbsolute,
    TooLong,
    Nul,
    Control,
    Bidi,
    DotDot,
    /// `//` first: A writes a path as `B:/abs`, and `B://host/x` is an address to A for a B
    /// named `http` or `https` (review round 1).
    DoubleSlash,
    NotUtf8,
}

impl fmt::Display for PathProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PathProblem::NotAbsolute => "is not an absolute path",
            PathProblem::TooLong => "is longer than 4096 bytes",
            PathProblem::Nul => "holds a NUL",
            PathProblem::Control => "holds a control character",
            PathProblem::Bidi => "holds a bidi control",
            PathProblem::DotDot => "holds a .. component",
            PathProblem::DoubleSlash => "starts with //",
            PathProblem::NotUtf8 => "is not UTF-8",
        })
    }
}

/// U+202A–U+202E, U+2066–U+2069, U+200E, U+200F and U+061C: the bidi controls of 11 §7
/// (`.prd/11-origin.md`, the title rule O29), which 16 §7 refuses in a path.
pub fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}'
    )
}

/// `path` as 16 §7 takes it.
pub fn check_path(path: &str) -> Result<(), PathProblem> {
    if !path.starts_with('/') {
        return Err(PathProblem::NotAbsolute);
    }
    if path.starts_with("//") {
        return Err(PathProblem::DoubleSlash);
    }
    if path.len() > MAX_PATH_BYTES {
        return Err(PathProblem::TooLong);
    }
    for c in path.chars() {
        if c == '\0' {
            return Err(PathProblem::Nul);
        }
        // `char::is_control` is Unicode's Cc: C0, DEL and C1.
        if c.is_control() {
            return Err(PathProblem::Control);
        }
        if is_bidi_control(c) {
            return Err(PathProblem::Bidi);
        }
    }
    // `/../` and a last `/..` alike: no component is `..`.
    if path.split('/').any(|part| part == "..") {
        return Err(PathProblem::DotDot);
    }
    Ok(())
}

/// A's label as B takes it before printing it: 1 to 255 bytes, no control or bidi character.
pub fn check_label(label: &str) -> bool {
    (1..=255).contains(&label.len()) && !label.chars().any(|c| c.is_control() || is_bidi_control(c))
}
