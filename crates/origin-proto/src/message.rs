//! The messages (16 §6): B's [`Request`], A's [`Answer`], the [`Refusal`]s A answers with — fixed
//! sentences that never name A's paths or environment — and the line framing both sides read with.

use crate::address::{check_address_path, Address, AddressProblem, Scheme};
use crate::json::{self, Value};
use crate::path::{check_path, PathProblem};
use crate::{MAX_PATHS, MAX_REQUEST};
use std::fmt;
use std::io::{self, BufRead, Read as _};
use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;

/// The protocol's version, `"v"` in every request.
pub const VERSION: i64 = 1;

/// What A's sopen is asked to open with, beside the path (16 §7's whitelist).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub hex: bool,
    pub gui: bool,
}

impl Flags {
    /// The flags as A's child takes them, `--gui` before `--hex` as `forward` writes them.
    pub fn args(self) -> Vec<&'static str> {
        let mut args = Vec::new();
        if self.gui {
            args.push("--gui");
        }
        if self.hex {
            args.push("--hex");
        }
        args
    }

    /// The flags' words in a request.
    fn words(self) -> Vec<&'static str> {
        let mut words = Vec::new();
        if self.hex {
            words.push("hex");
        }
        if self.gui {
            words.push("gui");
        }
        words
    }
}

/// B's request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Hello,
    /// B's own files, each an absolute path on B (16 §4: `realpath` on B).
    Open {
        paths: Vec<String>,
        flags: Flags,
    },
    /// An address on B's own loopback (16 §6, owner message 40 item 9): A shows it in sopen's
    /// address window, through a tunnel over the session.
    Address(Address),
}

impl Request {
    /// The request's line, `\n` included — refused as A would refuse it, so B never sends what A
    /// reads as an error.
    pub fn to_line(&self) -> Result<String, Refusal> {
        let mut line = format!("{{\"v\":{VERSION},\"op\":");
        match self {
            Request::Hello => line.push_str("\"hello\"}"),
            Request::Open { paths, flags } => {
                check_paths(paths.iter().map(String::as_str))?;
                line.push_str("\"open\",\"paths\":[");
                for (i, path) in paths.iter().enumerate() {
                    if i > 0 {
                        line.push(',');
                    }
                    json::write_str(&mut line, path);
                }
                line.push_str("],\"flags\":[");
                for (i, word) in flags.words().into_iter().enumerate() {
                    if i > 0 {
                        line.push(',');
                    }
                    json::write_str(&mut line, word);
                }
                line.push_str("]}");
            }
            Request::Address(address) => {
                address.check().map_err(Refusal::Address)?;
                line.push_str("\"address\",\"scheme\":");
                json::write_str(&mut line, address.scheme.word());
                line.push_str(",\"host\":");
                json::write_str(&mut line, &address.host);
                line.push_str(&format!(",\"port\":{},\"path\":", address.port));
                json::write_str(&mut line, &address.path);
                line.push('}');
            }
        }
        if line.len() > MAX_REQUEST {
            return Err(Refusal::TooLong);
        }
        line.push('\n');
        Ok(line)
    }
}

/// 16 §7's counts and every path's rules, in that order.
fn check_paths<'a>(paths: impl ExactSizeIterator<Item = &'a str>) -> Result<(), Refusal> {
    match paths.len() {
        0 => return Err(Refusal::NoPaths),
        n if n > MAX_PATHS => return Err(Refusal::TooManyPaths),
        _ => {}
    }
    for (i, path) in paths.enumerate() {
        check_path(path).map_err(|problem| Refusal::Path(i, problem))?;
    }
    Ok(())
}

/// A's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// To `hello`: A's short host name (it names the session in B's messages and picks among
    /// sessions) and when the session started, in Unix seconds.
    Hello { label: String, started: u64 },
    /// To `open`: A's sopen was started.
    Started,
    /// To `open`: refused, with its fixed sentence.
    Refused(String),
    /// After [`Answer::Started`]: A's sopen ended with this code ([`ended_code`]).
    Ended(i64),
}

impl Answer {
    /// The answer's line, `\n` included.
    pub fn to_line(&self) -> String {
        let mut line = String::new();
        match self {
            Answer::Hello { label, started } => {
                line.push_str("{\"label\":");
                json::write_str(&mut line, label);
                line.push_str(&format!(",\"started\":{started}}}"));
            }
            Answer::Started => line.push_str("{\"started\":true}"),
            Answer::Refused(msg) => {
                line.push_str("{\"ok\":false,\"msg\":");
                json::write_str(&mut line, msg);
                line.push('}');
            }
            Answer::Ended(code) => line.push_str(&format!("{{\"ended\":{code}}}")),
        }
        line.push('\n');
        line
    }
}

/// Why A refuses a request: its [`fmt::Display`] is the fixed sentence sent to B
/// (`{"ok":false,"msg":…}`), which names nothing of A's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Longer than [`MAX_REQUEST`].
    TooLong,
    /// Not one JSON object of the schema (a missing or mistyped field included).
    Unreadable,
    /// Another protocol version.
    Version(i64),
    /// An op other than `hello` and `open`.
    Op,
    /// A field the op does not take.
    Field,
    /// An `open` with no path.
    NoPaths,
    /// More than [`MAX_PATHS`].
    TooManyPaths,
    /// A flag other than `hex` and `gui`.
    Flag,
    /// The path at this index (0-based) breaks 16 §7.
    Path(usize, PathProblem),
    /// [`MAX_CHILDREN`](crate::MAX_CHILDREN) of this session's opens are still running.
    Busy,
    /// More than [`MAX_OPENS_PER_MINUTE`](crate::MAX_OPENS_PER_MINUTE) opens this minute.
    Rate,
    /// The file is not on B (A's stat over SFTP); `on` is B as A names it.
    NoSuchFile { on: String },
    /// An `address` that does not go through the session (16 §6, §7).
    Address(AddressProblem),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TooLong => f.write_str("the request is longer than 8 KiB"),
            Refusal::Unreadable => f.write_str("the request is not a line this sopen reads"),
            Refusal::Version(v) => write!(
                f,
                "the request is protocol v{v} and this sopen reads v{VERSION} — update one of them"
            ),
            Refusal::Op => f.write_str("only hello and open are asked of this sopen"),
            Refusal::Field => f.write_str("the request has a field this sopen does not take"),
            Refusal::NoPaths => f.write_str("the request names no file"),
            Refusal::TooManyPaths => write!(f, "more than {MAX_PATHS} files in one request"),
            Refusal::Flag => f.write_str("the only flags are hex and gui"),
            Refusal::Path(i, problem) => write!(f, "file {} {problem}", i + 1),
            Refusal::Busy => write!(
                f,
                "{} opens from this session are still running — close one of their windows first",
                crate::MAX_CHILDREN
            ),
            Refusal::Rate => write!(
                f,
                "more than {} opens in a minute — wait a moment",
                crate::MAX_OPENS_PER_MINUTE
            ),
            Refusal::NoSuchFile { on } => write!(f, "no such file on {on}"),
            Refusal::Address(problem) => write!(f, "the address {problem}"),
        }
    }
}

/// B's request as A reads it: one line, its `\n` taken off. Strict — a field the op does not
/// take, a duplicate key, a mistyped value or a flag off the whitelist is refused, never passed
/// over. A key no op takes is refused before the op is read, as every A before the `address` op
/// did (16 §6: B tells an older A by that).
pub fn parse_request(line: &[u8]) -> Result<Request, Refusal> {
    if line.len() > MAX_REQUEST {
        return Err(Refusal::TooLong);
    }
    let text = std::str::from_utf8(line).map_err(|_| Refusal::Unreadable)?;
    let Some(Value::Object(fields)) = json::parse(text) else {
        return Err(Refusal::Unreadable);
    };
    let (mut version, mut op, mut paths, mut flags, mut unknown) = (None, None, None, None, false);
    let mut address = AddressFields::default();
    for (key, value) in fields {
        match key.as_str() {
            "v" => version = Some(value),
            "op" => op = Some(value),
            "paths" => paths = Some(value),
            "flags" => flags = Some(value),
            "scheme" => address.scheme = Some(value),
            "host" => address.host = Some(value),
            "port" => address.port = Some(value),
            "path" => address.path = Some(value),
            _ => unknown = true,
        }
    }
    match version {
        Some(Value::Int(VERSION)) => {}
        Some(Value::Int(other)) => return Err(Refusal::Version(other)),
        _ => return Err(Refusal::Unreadable),
    }
    if unknown {
        return Err(Refusal::Field);
    }
    let Some(Value::Str(op)) = op else {
        return Err(Refusal::Unreadable);
    };
    match op.as_str() {
        "hello" if paths.is_some() || flags.is_some() || address.any() => Err(Refusal::Field),
        "hello" => Ok(Request::Hello),
        "open" if address.any() => Err(Refusal::Field),
        "open" => {
            let Some(Value::Array(items)) = paths else {
                return Err(Refusal::Unreadable);
            };
            let paths = strings(items).ok_or(Refusal::Unreadable)?;
            check_paths(paths.iter().map(String::as_str))?;
            let flags = match flags {
                None => Flags::default(),
                Some(Value::Array(items)) => {
                    let mut flags = Flags::default();
                    for word in strings(items).ok_or(Refusal::Unreadable)? {
                        match word.as_str() {
                            "hex" => flags.hex = true,
                            "gui" => flags.gui = true,
                            _ => return Err(Refusal::Flag),
                        }
                    }
                    flags
                }
                Some(_) => return Err(Refusal::Unreadable),
            };
            Ok(Request::Open { paths, flags })
        }
        "address" if paths.is_some() || flags.is_some() => Err(Refusal::Field),
        "address" => address.read().map(Request::Address),
        _ => Err(Refusal::Op),
    }
}

/// An `address` request's fields as read, before they are checked.
#[derive(Default)]
struct AddressFields {
    scheme: Option<Value>,
    host: Option<Value>,
    port: Option<Value>,
    path: Option<Value>,
}

impl AddressFields {
    fn any(&self) -> bool {
        self.scheme.is_some() || self.host.is_some() || self.port.is_some() || self.path.is_some()
    }

    /// The address, every field there and of its type, then checked as B's builder checks it
    /// ([`Address::check`]).
    fn read(self) -> Result<Address, Refusal> {
        let (
            Some(Value::Str(scheme)),
            Some(Value::Str(host)),
            Some(Value::Int(port)),
            Some(Value::Str(path)),
        ) = (self.scheme, self.host, self.port, self.path)
        else {
            return Err(Refusal::Unreadable);
        };
        let scheme = Scheme::of_word(&scheme).ok_or(Refusal::Address(AddressProblem::Scheme))?;
        let port = u16::try_from(port)
            .ok()
            .filter(|&p| p != 0)
            .ok_or(Refusal::Address(AddressProblem::Port))?;
        check_address_path(&path).map_err(Refusal::Address)?;
        let address = Address {
            scheme,
            host,
            port,
            path,
        };
        address.check().map_err(Refusal::Address)?;
        Ok(address)
    }
}

/// Every item a string, else `None`.
fn strings(items: Vec<Value>) -> Option<Vec<String>> {
    items
        .into_iter()
        .map(|item| match item {
            Value::Str(text) => Some(text),
            _ => None,
        })
        .collect()
}

/// `line` as a JSON object's fields, for B's tolerant reading of A's answers.
fn fields(line: &[u8]) -> Option<Vec<(String, Value)>> {
    match json::parse(std::str::from_utf8(line).ok()?)? {
        Value::Object(fields) => Some(fields),
        _ => None,
    }
}

fn field<'a>(fields: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// A's answer to `hello`, as B reads it: `(label, started)`; `None` for anything else. Fields it
/// does not know are passed over (a newer A).
pub fn parse_hello(line: &[u8]) -> Option<(String, u64)> {
    let fields = fields(line)?;
    let (Some(Value::Str(label)), Some(Value::Int(started))) =
        (field(&fields, "label"), field(&fields, "started"))
    else {
        return None;
    };
    if !crate::check_label(label) {
        return None;
    }
    Some((label.clone(), u64::try_from(*started).ok()?))
}

/// A's answer to `open` — [`Answer::Started`], [`Answer::Refused`] or [`Answer::Ended`] — as B
/// reads it; `None` for anything else.
pub fn parse_open_answer(line: &[u8]) -> Option<Answer> {
    let fields = fields(line)?;
    if let Some(Value::Int(code)) = field(&fields, "ended") {
        return Some(Answer::Ended(*code));
    }
    if let Some(Value::Bool(true)) = field(&fields, "started") {
        return Some(Answer::Started);
    }
    match (field(&fields, "ok"), field(&fields, "msg")) {
        (Some(Value::Bool(false)), Some(Value::Str(msg))) => Some(Answer::Refused(msg.clone())),
        _ => None,
    }
}

/// One line read by [`read_line`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// Its bytes, the `\n` taken off (a last line without one at the end of the input counts).
    Line(Vec<u8>),
    /// Longer than the cap; the rest is left unread.
    TooLong,
    /// The input ended before any byte.
    End,
}

/// The next line of `reader`, at most `cap` bytes before its `\n`. A buffered reader keeps what
/// came after the line (`started` and `ended` in one read) for the next call.
pub fn read_line(reader: &mut impl BufRead, cap: usize) -> io::Result<Line> {
    let mut line = Vec::new();
    let limit = u64::try_from(cap).unwrap_or(u64::MAX).saturating_add(1);
    if reader.take(limit).read_until(b'\n', &mut line)? == 0 {
        return Ok(Line::End);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    if line.len() > cap {
        return Ok(Line::TooLong);
    }
    Ok(Line::Line(line))
}

/// What A sends in `{"ended":…}` for its child's status: its exit code, or 128 + the signal that
/// ended it, as a shell says it.
pub fn ended_code(status: ExitStatus) -> i64 {
    match (status.code(), status.signal()) {
        (Some(code), _) => i64::from(code),
        (None, Some(signal)) => 128 + i64::from(signal),
        (None, None) => 1,
    }
}

/// B's exit code for A's `ended` (16 §4): 0, 1, 2 and 3 as A's sopen meant them; anything else
/// — a signal there — 1.
pub fn exit_code(ended: i64) -> u8 {
    match ended {
        0..=3 => ended as u8,
        _ => 1,
    }
}

/// What B prints for A's `ended`: `opened on <label>` for 0, else the fixed sentence for the code
/// (a status above 128 is most likely a signal, said as a guess as `forward` says it).
pub fn ended_line(label: &str, ended: i64) -> String {
    match ended {
        0 => format!("opened on {label}"),
        129..=254 => format!(
            "sopen on {label} ended with status {ended} (signal {}?)",
            ended - 128
        ),
        _ => format!("sopen on {label} ended with status {ended}"),
    }
}
