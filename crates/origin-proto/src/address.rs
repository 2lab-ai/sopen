//! An address B reaches on its own loopback (16 §4, §6, §7; owner message 40 item 9): inside a
//! `sopen B` session, `sopen http://127.0.0.1:<port>/` opens on A's screen, in sopen's address
//! window, the page as B reaches it — through a tunnel over the session. This module is the one
//! copy of what goes through: B's client and B's real sopen read the address with [`parse`], and
//! A's handler and A's child check it again with [`Address::check`] (by way of
//! [`crate::parse_request`] and [`parse`]) — A never trusts B's checking, and never reads an
//! authority B wrote: the request carries the scheme, the host word, the port and the path apart.
//!
//! **What goes through**: `http` or `https` (any case on B; lower case in the request), a host
//! that is B's own loopback written plainly — `localhost` (any case on B), a dotted quad in
//! `127.0.0.0/8` of plain decimal octets, or `[::1]` (any spelling of `::1` on B) — a port
//! 1–65535 (the scheme's when none is written), and a path: from its first `/` (one is put
//! before a bare query), query kept, fragment dropped on B; no control, bidi control or format
//! character (Unicode Cf: U+200B, U+FEFF…), no space, no `\`, not `//` first, at most [`MAX_ADDRESS_PATH`] bytes. Nothing else: another host
//! would make A resolve B's names (a proxy), which this is not. An address with a user or
//! password is refused on B ([`AddressProblem::UserInfo`]): the request has no field for it,
//! and nothing of it is sent.

use std::fmt;

/// An address's path and query, in bytes (16 §6).
pub const MAX_ADDRESS_PATH: usize = 2048;

/// The address's scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    /// The scheme's word in a request and in a URL: `http`, `https`.
    pub fn word(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
        }
    }

    /// The scheme of `word` as a request carries it (lower case only).
    pub fn of_word(word: &str) -> Option<Scheme> {
        match word {
            "http" => Some(Scheme::Http),
            "https" => Some(Scheme::Https),
            _ => None,
        }
    }

    /// The port an address of this scheme has when none is written.
    pub fn default_port(self) -> u16 {
        match self {
            Scheme::Http => 80,
            Scheme::Https => 443,
        }
    }
}

/// An address on B's loopback, as the request carries it (16 §6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub scheme: Scheme,
    /// `localhost`, a dotted quad in `127.0.0.0/8`, or `[::1]` — as a URL's authority holds it.
    pub host: String,
    pub port: u16,
    /// From the first `/`, the query included, no fragment.
    pub path: String,
}

/// Why an address does not go through the session; [`fmt::Display`] ends A's fixed sentence
/// (`the address …`) and B's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressProblem {
    /// A scheme other than `http` and `https`.
    Scheme,
    /// A host that is not B's loopback written plainly.
    Host,
    /// A port outside 1–65535, or not plain digits.
    Port,
    /// A user or password before the host (refused on B; A's request has no field for it).
    UserInfo,
    /// A path that does not start with `/`.
    PathStart,
    /// A path that starts with `//`.
    DoubleSlash,
    /// A control (C0, DEL, C1), bidi control or format character (Unicode's Cf: U+200B, U+FEFF…).
    Control,
    /// A space or other white space (`%20` is one, written so).
    Space,
    /// A `\` in the path.
    Backslash,
    /// A `#` in the path: the fragment stays on B.
    Fragment,
    /// A path longer than [`MAX_ADDRESS_PATH`] bytes.
    TooLong,
    /// Not an address sopen reads at all (an IPv6 host without its `]`, no host).
    Malformed,
}

impl fmt::Display for AddressProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AddressProblem::Scheme => "is not http:// or https://",
            AddressProblem::Host => {
                "is not on this machine's loopback (localhost, 127.0.0.0/8 or [::1], written \
                 plainly)"
            }
            AddressProblem::Port => "has a port outside 1-65535",
            AddressProblem::UserInfo => "carries a user or password",
            AddressProblem::PathStart => "has a path that does not start with /",
            AddressProblem::DoubleSlash => "has a path that starts with //",
            AddressProblem::Control => "holds a control, bidi control or format character",
            AddressProblem::Space => "holds a space (write it as %20)",
            AddressProblem::Backslash => "holds a \\",
            AddressProblem::Fragment => "holds a # (a fragment stays where it was typed)",
            AddressProblem::TooLong => "has a path longer than 2048 bytes",
            AddressProblem::Malformed => "is not an address sopen reads",
        })
    }
}

impl Address {
    /// The request's rules ([`crate::parse_request`] and [`crate::Request::to_line`] alike):
    /// the host one of the loopback words as written here, the port 1–65535, the path's rules.
    pub fn check(&self) -> Result<(), AddressProblem> {
        if !is_loopback_word(&self.host) {
            return Err(AddressProblem::Host);
        }
        if self.port == 0 {
            return Err(AddressProblem::Port);
        }
        check_address_path(&self.path)
    }

    /// The address whole, its port written: what A's child is given and reads back with
    /// [`parse`] — `<scheme>://<host>:<port><path>`.
    pub fn url(&self) -> String {
        format!(
            "{}://{}:{}{}",
            self.scheme.word(),
            self.host,
            self.port,
            self.path
        )
    }

    /// The address as sopen prints it — [`Address::url`] with the query as `?…`, as the app's
    /// `url::redacted` shows it (no user or password can be in it, nor a fragment).
    pub fn shown(&self) -> String {
        let url = self.url();
        match url.find('?') {
            Some(at) => format!("{}?…", &url[..at]),
            None => url,
        }
    }

    /// The host as B's sshd is asked for it (`ssh -W <host>:<port>`): the same words, `[::1]`
    /// in its brackets (measured: OpenSSH 10.3 takes `-W [::1]:<port>`).
    pub fn forward_target(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// `host` is one of the loopback words as a request carries it: `localhost`, `[::1]`, or a
/// dotted quad in `127.0.0.0/8` of plain decimal octets (no leading zero).
pub fn is_loopback_word(host: &str) -> bool {
    host == "localhost" || host == "[::1]" || plain_quad(host).is_some_and(|q| q[0] == 127)
}

/// `text` as four plain decimal octets (`0`, or 1–255 with no leading zero), else `None`.
fn plain_quad(text: &str) -> Option<[u8; 4]> {
    let mut quad = [0u8; 4];
    let mut parts = text.split('.');
    for octet in &mut quad {
        let part = parts.next()?;
        let plain = !part.is_empty()
            && part.len() <= 3
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'));
        if !plain {
            return None;
        }
        *octet = part.parse().ok()?;
    }
    parts.next().is_none().then_some(quad)
}

/// A path as the request carries it (16 §6).
pub fn check_address_path(path: &str) -> Result<(), AddressProblem> {
    if !path.starts_with('/') {
        return Err(AddressProblem::PathStart);
    }
    if path.starts_with("//") {
        return Err(AddressProblem::DoubleSlash);
    }
    if path.len() > MAX_ADDRESS_PATH {
        return Err(AddressProblem::TooLong);
    }
    for c in path.chars() {
        if c.is_control() || crate::is_bidi_control(c) || crate::path::is_format_char(c) {
            return Err(AddressProblem::Control);
        }
        if c.is_whitespace() {
            return Err(AddressProblem::Space);
        }
        if c == '\\' {
            return Err(AddressProblem::Backslash);
        }
        if c == '#' {
            return Err(AddressProblem::Fragment);
        }
    }
    Ok(())
}

/// `arg` as an address that goes through the session: `None` when it is not an `http://` or
/// `https://` address at all (any case, as the app's `url::parse` reads one); else the address
/// — the host's words put as the request carries them, a `/` before a bare query, the fragment
/// dropped — or why it does not go through.
pub fn parse(arg: &str) -> Option<Result<Address, AddressProblem>> {
    let scheme = [Scheme::Http, Scheme::Https].into_iter().find(|scheme| {
        let head = format!("{}://", scheme.word());
        arg.get(..head.len())
            .is_some_and(|got| got.eq_ignore_ascii_case(&head))
    })?;
    Some(parse_after(arg, scheme))
}

fn parse_after(arg: &str, scheme: Scheme) -> Result<Address, AddressProblem> {
    // As the app's `url::parse` refuses them, anywhere in the address.
    if arg
        .chars()
        .any(|c| c.is_control() || crate::is_bidi_control(c) || crate::path::is_format_char(c))
    {
        return Err(AddressProblem::Control);
    }
    if arg.chars().any(char::is_whitespace) {
        return Err(AddressProblem::Space);
    }
    let after = &arg[scheme.word().len() + 3..];
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (authority, rest) = after.split_at(end);
    if authority.contains('@') {
        return Err(AddressProblem::UserInfo);
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(inside) => {
            let close = inside.find(']').ok_or(AddressProblem::Malformed)?;
            let ip: std::net::Ipv6Addr =
                inside[..close].parse().map_err(|_| AddressProblem::Host)?;
            if ip != std::net::Ipv6Addr::LOCALHOST {
                return Err(AddressProblem::Host);
            }
            let port = match &inside[close + 1..] {
                "" => None,
                after => Some(after.strip_prefix(':').ok_or(AddressProblem::Malformed)?),
            };
            ("[::1]".to_string(), port)
        }
        None => {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            if host.is_empty() {
                return Err(AddressProblem::Malformed);
            }
            let host = if host.eq_ignore_ascii_case("localhost") {
                "localhost".to_string()
            } else {
                host.to_string()
            };
            (host, port)
        }
    };
    if !is_loopback_word(&host) {
        return Err(AddressProblem::Host);
    }
    let port = match port {
        None | Some("") => scheme.default_port(),
        Some(p) if !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) => {
            match p.parse::<u16>() {
                Ok(port) if port != 0 => port,
                _ => return Err(AddressProblem::Port),
            }
        }
        Some(_) => return Err(AddressProblem::Port),
    };
    // The fragment stays here; a bare query gets the path's `/`.
    let rest = &rest[..rest.find('#').unwrap_or(rest.len())];
    let path = match rest.starts_with('/') {
        true => rest.to_string(),
        false => format!("/{rest}"),
    };
    let address = Address {
        scheme,
        host,
        port,
        path,
    };
    address.check()?;
    Ok(address)
}

#[cfg(test)]
mod tests;
