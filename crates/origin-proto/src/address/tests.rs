//! 16 §6's `address` op (owner message 40 item 9): B's reading of an address, the one line each
//! way, every rule refused by the builder and by A's strict reader alike, and an A from before
//! the op — the base commit's own reader, byte for byte — answered so that B says A is older.

use super::*;
use crate::client::discover::Found;
use crate::client::open::{address_request, ask_address, refused_line};
use crate::session;
use crate::{parse_open_answer, parse_request, Answer, Refusal, Request};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;

/// The reader of every A before the `address` op: the base commit's `message.rs`, unchanged —
/// [`older_is_the_base_commits_own_file`] holds it to that file's git blob id.
// As a private module the file's public names are crate-private, which these lints see.
#[allow(dead_code, clippy::enum_variant_names)]
#[path = "../older_message.rs"]
mod older;

fn address(scheme: Scheme, host: &str, port: u16, path: &str) -> Address {
    Address {
        scheme,
        host: host.to_string(),
        port,
        path: path.to_string(),
    }
}

fn line_of(request: &Request) -> Vec<u8> {
    let mut line = request.to_line().unwrap().into_bytes();
    assert_eq!(line.pop(), Some(b'\n'));
    line
}

#[test]
fn an_address_is_one_line_and_reads_back() {
    let a = address(Scheme::Http, "127.0.0.1", 18437, "/a?b");
    let request = Request::Address(a.clone());
    assert_eq!(
        request.to_line().unwrap(),
        "{\"v\":1,\"op\":\"address\",\"scheme\":\"http\",\"host\":\"127.0.0.1\",\"port\":18437,\
         \"path\":\"/a?b\"}\n"
    );
    assert_eq!(parse_request(&line_of(&request)), Ok(request));
    for a in [
        address(Scheme::Https, "localhost", 443, "/"),
        address(Scheme::Http, "[::1]", 8080, "/사진?q=\"x\""),
        address(Scheme::Http, "127.255.0.9", 1, "/x"),
    ] {
        let request = Request::Address(a);
        assert_eq!(parse_request(&line_of(&request)), Ok(request));
    }
    assert_eq!(a.url(), "http://127.0.0.1:18437/a?b");
    assert_eq!(a.shown(), "http://127.0.0.1:18437/a?…");
    assert_eq!(a.forward_target(), "127.0.0.1:18437");
}

/// B's reading of what it was given: the scheme in any case, `localhost` in any case and any
/// spelling of `::1` put as the request carries them, the scheme's port when none is written, a
/// `/` before a bare query, the fragment dropped — and what does not go through, each with its
/// problem; a non-address is no address at all.
#[test]
fn b_reads_an_address_as_the_request_carries_it() {
    let ok = |arg: &str| parse(arg).unwrap().unwrap();
    assert_eq!(
        ok("HTTP://LocalHost:3000/x?y#frag"),
        address(Scheme::Http, "localhost", 3000, "/x?y")
    );
    assert_eq!(
        ok("https://127.0.0.1"),
        address(Scheme::Https, "127.0.0.1", 443, "/")
    );
    assert_eq!(
        ok("http://127.0.0.1:"),
        address(Scheme::Http, "127.0.0.1", 80, "/")
    );
    assert_eq!(
        ok("http://127.0.0.1:9?q"),
        address(Scheme::Http, "127.0.0.1", 9, "/?q")
    );
    assert_eq!(
        ok("http://[0:0:0:0:0:0:0:1]:8/p"),
        address(Scheme::Http, "[::1]", 8, "/p")
    );
    assert_eq!(
        ok("http://127.9.8.7:65535/#x"),
        address(Scheme::Http, "127.9.8.7", 65535, "/")
    );
    for not_one in [
        "/tmp/x",
        "box:/x",
        "ftp://127.0.0.1/",
        "http:/127.0.0.1/",
        "httpx://a",
    ] {
        assert_eq!(parse(not_one), None, "{not_one}");
    }
    for (arg, problem) in [
        ("http://example.com/", AddressProblem::Host),
        ("http://128.0.0.1/", AddressProblem::Host),
        ("http://127.1/", AddressProblem::Host),
        ("http://0x7f.0.0.1/", AddressProblem::Host),
        ("http://127.000.0.1/", AddressProblem::Host),
        ("http://2130706433/", AddressProblem::Host),
        ("http://localhost./", AddressProblem::Host),
        ("http://localhost.example/", AddressProblem::Host),
        ("http://a.localhost/", AddressProblem::Host),
        ("http://[::2]/", AddressProblem::Host),
        ("http://[::ffff:127.0.0.1]/", AddressProblem::Host),
        ("http://[::1/", AddressProblem::Malformed),
        ("http:///x", AddressProblem::Malformed),
        ("http://user@127.0.0.1/", AddressProblem::UserInfo),
        ("http://user:pass@127.0.0.1/", AddressProblem::UserInfo),
        ("http://127.0.0.1@example.com/", AddressProblem::UserInfo),
        ("http://127.0.0.1:0/", AddressProblem::Port),
        ("http://127.0.0.1:65536/", AddressProblem::Port),
        ("http://127.0.0.1:+80/", AddressProblem::Port),
        ("http://127.0.0.1:80:80/", AddressProblem::Port),
        ("http://127.0.0.1:8/a b", AddressProblem::Space),
        ("http://127.0.0.1:8/a\u{3000}b", AddressProblem::Space),
        ("http://127.0.0.1:8/a\u{1b}b", AddressProblem::Control),
        ("http://127.0.0.1:8/a\u{202e}b", AddressProblem::Control),
        ("http://127.0.0.1:8/a\u{200b}b", AddressProblem::Control),
        ("http://127.0.0.1:8/\u{feff}", AddressProblem::Control),
        ("http://127.0.0.1:8/a\\b", AddressProblem::Backslash),
        (
            "http://127.0.0.1:8//evil.example/",
            AddressProblem::DoubleSlash,
        ),
    ] {
        assert_eq!(parse(arg), Some(Err(problem)), "{arg}");
    }
    let long = format!("http://127.0.0.1:8/{}", "a".repeat(MAX_ADDRESS_PATH));
    assert_eq!(parse(&long), Some(Err(AddressProblem::TooLong)));
    let longest = format!("http://127.0.0.1:8/{}", "a".repeat(MAX_ADDRESS_PATH - 1));
    assert!(parse(&longest).unwrap().is_ok());
}

/// 16 §6: whatever B's builder refuses, A's reader refuses with the same refusal — a host that is
/// not a loopback word, port 0, each control, `\`, `//`, a `#`, a space, past 2048 bytes — and
/// a field the op does not take, a missing or mistyped one, a scheme off the list.
#[test]
fn every_address_rule_is_refused_by_the_builder_and_the_reader() {
    let raw = |scheme: &str, host: &str, port: i64, path: &str| {
        let mut line = format!("{{\"v\":1,\"op\":\"address\",\"scheme\":\"{scheme}\",\"host\":");
        crate::json::write_str(&mut line, host);
        line.push_str(&format!(",\"port\":{port},\"path\":"));
        crate::json::write_str(&mut line, path);
        line.push('}');
        line
    };
    let mut cases: Vec<(Address, AddressProblem)> = vec![
        (
            address(Scheme::Http, "example.com", 80, "/"),
            AddressProblem::Host,
        ),
        (
            address(Scheme::Http, "127.0.0.01", 80, "/"),
            AddressProblem::Host,
        ),
        (
            address(Scheme::Http, "LOCALHOST", 80, "/"),
            AddressProblem::Host,
        ),
        (
            address(Scheme::Http, "[0::1]", 80, "/"),
            AddressProblem::Host,
        ),
        (
            address(Scheme::Http, "127.0.0.1:80@x", 80, "/"),
            AddressProblem::Host,
        ),
        (
            address(Scheme::Http, "127.0.0.1", 0, "/"),
            AddressProblem::Port,
        ),
        (
            address(Scheme::Http, "127.0.0.1", 8, "x"),
            AddressProblem::PathStart,
        ),
        (
            address(Scheme::Http, "127.0.0.1", 8, ""),
            AddressProblem::PathStart,
        ),
        (
            address(Scheme::Http, "127.0.0.1", 8, "//h/x"),
            AddressProblem::DoubleSlash,
        ),
        (
            address(Scheme::Http, "127.0.0.1", 8, "/a\\b"),
            AddressProblem::Backslash,
        ),
        (
            address(Scheme::Http, "127.0.0.1", 8, "/a#b"),
            AddressProblem::Fragment,
        ),
        (
            address(Scheme::Http, "127.0.0.1", 8, "/a b"),
            AddressProblem::Space,
        ),
        (
            address(
                Scheme::Http,
                "127.0.0.1",
                8,
                &format!("/{}", "a".repeat(2048)),
            ),
            AddressProblem::TooLong,
        ),
    ];
    for c in [
        '\0',
        '\u{1}',
        '\t',
        '\n',
        '\r',
        '\u{1b}',
        '\u{7f}',
        '\u{85}',
        '\u{9f}',
        '\u{200e}',
        // Format characters (Cf): invisible on a terminal.
        '\u{ad}',
        '\u{200b}',
        '\u{2060}',
        '\u{2064}',
        '\u{feff}',
        '\u{e0041}',
    ] {
        cases.push((
            address(Scheme::Http, "127.0.0.1", 8, &format!("/a{c}b")),
            AddressProblem::Control,
        ));
    }
    for (a, problem) in cases {
        let request = Request::Address(a.clone());
        assert_eq!(request.to_line(), Err(Refusal::Address(problem)), "{a:?}");
        let line = raw(a.scheme.word(), &a.host, i64::from(a.port), &a.path);
        assert_eq!(
            parse_request(line.as_bytes()),
            Err(Refusal::Address(problem)),
            "{line}"
        );
    }
    for (line, refusal) in [
        (raw("http", "127.0.0.1", 65536, "/"), Refusal::Address(AddressProblem::Port)),
        (raw("http", "127.0.0.1", -1, "/"), Refusal::Address(AddressProblem::Port)),
        (raw("ftp", "127.0.0.1", 21, "/"), Refusal::Address(AddressProblem::Scheme)),
        (raw("HTTP", "127.0.0.1", 80, "/"), Refusal::Address(AddressProblem::Scheme)),
        (
            "{\"v\":1,\"op\":\"address\",\"scheme\":\"http\",\"host\":\"127.0.0.1\",\"port\":8,\
             \"path\":\"/\",\"user\":\"u\"}"
                .to_string(),
            Refusal::Field,
        ),
        (
            "{\"v\":1,\"op\":\"address\",\"scheme\":\"http\",\"host\":\"127.0.0.1\",\"port\":8,\
             \"path\":\"/\",\"paths\":[\"/x\"]}"
                .to_string(),
            Refusal::Field,
        ),
        (
            "{\"v\":1,\"op\":\"address\",\"scheme\":\"http\",\"host\":\"127.0.0.1\",\"port\":8,\
             \"path\":\"/\",\"flags\":[]}"
                .to_string(),
            Refusal::Field,
        ),
        (
            "{\"v\":1,\"op\":\"open\",\"paths\":[\"/x\"],\"host\":\"127.0.0.1\"}".to_string(),
            Refusal::Field,
        ),
        (
            "{\"v\":1,\"op\":\"hello\",\"port\":8}".to_string(),
            Refusal::Field,
        ),
        (
            "{\"v\":1,\"op\":\"address\",\"scheme\":\"http\",\"host\":\"127.0.0.1\",\"port\":8}"
                .to_string(),
            Refusal::Unreadable,
        ),
        (
            "{\"v\":1,\"op\":\"address\",\"scheme\":\"http\",\"host\":\"127.0.0.1\",\"port\":\"8\",\
             \"path\":\"/\"}"
                .to_string(),
            Refusal::Unreadable,
        ),
        (
            "{\"v\":1,\"op\":\"address\",\"scheme\":\"http\",\"host\":\"127.0.0.1\",\"port\":8,\
             \"path\":\"/\",\"port\":9}"
                .to_string(),
            Refusal::Unreadable,
        ),
    ] {
        assert_eq!(parse_request(line.as_bytes()), Err(refusal), "{line}");
    }
}

/// What B says for an address that does not go through (16 §4): another host or scheme the
/// session's own sentence, a user or password its own — nothing of either sent.
#[test]
fn b_says_why_an_address_does_not_go_through() {
    let said = |arg: &str| address_request(parse(arg).unwrap(), "studio").unwrap_err();
    assert_eq!(
        said("http://example.com/"),
        "this sopen opens only this machine's files and addresses on its own loopback (on studio)"
    );
    assert_eq!(
        said("http://me:secret@127.0.0.1:8/"),
        "an address with a user or password does not go through the session to studio"
    );
    assert_eq!(
        said("http://127.0.0.1:8/a\\b"),
        "the address holds a \\, which the session does not carry"
    );
    let (line, shown) =
        address_request(parse("http://127.0.0.1:8/a?t=secret#f").unwrap(), "studio").unwrap();
    assert_eq!(shown, "http://127.0.0.1:8/a?…");
    assert!(!line.contains("#f"), "the fragment stays on B: {line}");
}

/// Git's blob id of `bytes`: SHA-1 over `blob <len>\0` and the bytes.
fn git_blob_id(bytes: &[u8]) -> String {
    let mut data = format!("blob {}\0", bytes.len()).into_bytes();
    data.extend_from_slice(bytes);
    sha1_hex(&data)
}

/// SHA-1 (FIPS 180-4), for [`git_blob_id`] only.
fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xefcd_ab89,
        0x98ba_dcfe,
        0x1032_5476,
        0xc3d2_e1f0,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (word, bytes) in w.iter_mut().zip(block.chunks(4)) {
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5a82_7999),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// The older A is the base commit's reader itself, not a stand-in: its file's blob id is the one
/// `git rev-parse <base>:crates/origin-proto/src/message.rs` gives.
#[test]
fn older_is_the_base_commits_own_file() {
    assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(
        git_blob_id(include_bytes!("../older_message.rs")),
        "a92fcc9610be94e3fae4d2b4bb9c275f137a5109"
    );
}

/// 16 §6, version skew: every A shipped before the op reads its keys as fields it does not take
/// and refuses it with that sentence — the base commit's reader itself — and B, asking an
/// address, says A is older (exit 1). The two sentences B takes so are pinned: as those A's say
/// them, and as this A still says them for any other request.
#[test]
fn an_older_a_answers_the_op_and_b_says_it_is_older() {
    let request = Request::Address(address(Scheme::Http, "127.0.0.1", 18437, "/"));
    let line = line_of(&request);
    let refusal = older::parse_request(&line).unwrap_err();
    assert_eq!(refusal, older::Refusal::Field);
    assert_eq!(refusal.to_string(), session::OLDER_FIELD);
    assert_eq!(older::Refusal::Op.to_string(), session::OLDER_OP);
    assert_eq!(Refusal::Field.to_string(), session::OLDER_FIELD);
    assert_eq!(Refusal::Op.to_string(), session::OLDER_OP);
    // And the older A's `open` still reads as this one's: the op changes nothing of it.
    let open = br#"{"v":1,"op":"open","paths":["/x"],"flags":["hex"]}"#;
    assert!(older::parse_request(open).is_ok() && parse_request(open).is_ok());

    // Over a socket: the older A answers as its handler does, B's `ask_address` hears it.
    let dir = std::env::temp_dir().join(format!("opa-{}-older", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("a.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let a = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut got = String::new();
        reader.read_line(&mut got).unwrap();
        let answer = match older::parse_request(got.trim_end_matches('\n').as_bytes()) {
            Err(refusal) => older::Answer::Refused(refusal.to_string()),
            Ok(other) => panic!("the older A took {other:?}"),
        };
        (&stream).write_all(answer.to_line().as_bytes()).unwrap();
        answer.to_line()
    });
    let found = Found {
        socket: socket.clone(),
        label: "studio".to_string(),
        started: 1,
        by_scan: false,
    };
    let text = String::from_utf8(line.clone()).unwrap() + "\n";
    let code = ask_address(&found, &text, "http://127.0.0.1:18437/");
    let answered = a.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, 1);
    let Some(Answer::Refused(msg)) = parse_open_answer(answered.trim_end().as_bytes()) else {
        panic!("{answered}");
    };
    assert_eq!(
        refused_line("studio", &msg, Some("http://127.0.0.1:18437/")),
        "studio's sopen is older than this one: update it there to open an address from here"
    );
    // A file's refusal is A's own sentence, whatever it is.
    assert_eq!(refused_line("studio", &msg, None), msg);
}

/// The reverse skew (16 §6): every line an older B writes reads on this A as on the older one —
/// its `hello` and `open` (the older builder's own lines), and a table of lines with an older B's
/// keys, well-formed or not — the same request, or the same refusal's sentence.
#[test]
fn an_older_bs_lines_read_as_they_did() {
    let olds = [
        older::Request::Hello,
        older::Request::Open {
            paths: vec!["/home/u/a b.txt".into(), "/srv/x".into()],
            flags: older::Flags {
                hex: true,
                gui: true,
            },
        },
        older::Request::Open {
            paths: vec!["/x".into()],
            flags: older::Flags::default(),
        },
    ];
    for old in olds {
        let line = old.to_line().unwrap();
        let line = line.trim_end_matches('\n').as_bytes();
        let new = parse_request(line).unwrap();
        let same = match (&old, &new) {
            (older::Request::Hello, Request::Hello) => true,
            (older::Request::Open { paths: a, flags: f }, Request::Open { paths: b, flags: g }) => {
                a == b && (f.hex, f.gui) == (g.hex, g.gui)
            }
            _ => false,
        };
        assert!(same, "{old:?} read as {new:?}");
    }
    let mut lines: Vec<String> = Vec::new();
    for op in ["\"hello\"", "\"open\"", "\"exec\"", "1", "null"] {
        for paths in [
            "",
            ",\"paths\":[\"/x\"]",
            ",\"paths\":[]",
            ",\"paths\":\"/x\"",
            ",\"paths\":[\"x\"]",
        ] {
            for flags in [
                "",
                ",\"flags\":[\"hex\"]",
                ",\"flags\":[\"app\"]",
                ",\"flags\":{}",
            ] {
                for v in ["\"v\":1,", "\"v\":2,", ""] {
                    lines.push(format!("{{{v}\"op\":{op}{paths}{flags}}}"));
                }
            }
        }
    }
    lines.push("not json".into());
    lines.push("{\"v\":1,\"op\":\"open\",\"paths\":[\"/a\"],\"env\":{}}".into());
    for line in &lines {
        let (old, new) = (
            older::parse_request(line.as_bytes()),
            parse_request(line.as_bytes()),
        );
        let same = match (&old, &new) {
            (Ok(a), Ok(b)) => format!("{a:?}") == format!("{b:?}"),
            (Err(a), Err(b)) => a.to_string() == b.to_string(),
            _ => false,
        };
        assert!(same, "{line}: older {old:?}, this {new:?}");
    }
}
