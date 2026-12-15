//! 16 §8 SS-2/SS-3's protocol half: framing and the 8 KiB cap, every path rule, the flags
//! whitelist, the strict reader A's handler uses, the answers B reads, and the layout both sides
//! share.

use super::*;
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

fn open(paths: &[&str], flags: Flags) -> Request {
    Request::Open {
        paths: paths.iter().map(|p| p.to_string()).collect(),
        flags,
    }
}

fn line_of(request: &Request) -> Vec<u8> {
    let mut line = request.to_line().unwrap().into_bytes();
    assert_eq!(line.pop(), Some(b'\n'), "a request's line ends with \\n");
    line
}

#[test]
fn requests_are_one_line_each_and_read_back() {
    assert_eq!(
        Request::Hello.to_line().unwrap(),
        "{\"v\":1,\"op\":\"hello\"}\n"
    );
    let both = Flags {
        hex: true,
        gui: true,
    };
    let request = open(
        &["/home/u/a b.txt", "/srv/\"q\"\\x", "/home/u/사진.png"],
        both,
    );
    let line = request.to_line().unwrap();
    assert_eq!(line.matches('\n').count(), 1, "{line}");
    assert_eq!(
        line,
        "{\"v\":1,\"op\":\"open\",\"paths\":[\"/home/u/a b.txt\",\"/srv/\\\"q\\\"\\\\x\",\
         \"/home/u/사진.png\"],\"flags\":[\"hex\",\"gui\"]}\n"
    );
    assert_eq!(parse_request(&line_of(&request)), Ok(request));
    let plain = open(&["/x"], Flags::default());
    assert_eq!(parse_request(&line_of(&plain)), Ok(plain));
    assert_eq!(
        parse_request(br#"{"v":1,"op":"hello"}"#),
        Ok(Request::Hello)
    );
    // `flags` may be left out; whitespace between tokens is JSON's.
    assert_eq!(
        parse_request(b" { \"op\" : \"open\" , \"v\" : 1 , \"paths\" : [ \"/x\" ] } \r"),
        Ok(open(&["/x"], Flags::default()))
    );
}

#[test]
fn the_8_kib_cap_wins_over_the_counts() {
    // Sixteen paths, each legal (3 000 bytes < 4 096): together far over 8 KiB.
    let long = format!("/{}", "p".repeat(2999));
    let sixteen: Vec<&str> = std::iter::repeat_n(long.as_str(), 16).collect();
    let request = open(&sixteen, Flags::default());
    assert_eq!(request.to_line(), Err(Refusal::TooLong));
    let mut line = String::from(r#"{"v":1,"op":"open","paths":["#);
    line.push_str(&vec![format!("\"{long}\""); 16].join(","));
    line.push_str("]}");
    assert_eq!(parse_request(line.as_bytes()), Err(Refusal::TooLong));
    // The boundary: 8 192 bytes are taken, 8 193 are not — by the builder and the reader alike.
    // Three legal paths (each under 4 096 bytes), the first padded to the byte.
    let three = |first: usize| {
        let a = format!("/{}", "a".repeat(first));
        let b = format!("/{}", "b".repeat(2700));
        let c = format!("/{}", "c".repeat(2700));
        open(&[&a, &b, &c], Flags::default())
    };
    let base = three(0).to_line().unwrap().len() - 1;
    let fits = three(MAX_REQUEST - base);
    assert_eq!(fits.to_line().unwrap().len(), MAX_REQUEST + 1);
    assert_eq!(parse_request(&line_of(&fits)), Ok(fits));
    assert_eq!(
        three(MAX_REQUEST - base + 1).to_line(),
        Err(Refusal::TooLong)
    );
    let mut over = line_of(&three(MAX_REQUEST - base));
    over.insert(over.len() - 2, b' ');
    assert_eq!(over.len(), MAX_REQUEST + 1);
    assert_eq!(parse_request(&over), Err(Refusal::TooLong));
}

#[test]
fn every_path_rule() {
    let refused = |path: &str| check_path(path).err();
    assert_eq!(refused("/home/u/a.txt"), None);
    assert_eq!(refused("/"), None);
    assert_eq!(refused("/home/u/사진 2026.png"), None, "Hangul passes");
    assert_eq!(refused("/a/..b/c.."), None, "a name with dots is not ..");
    assert_eq!(refused("/a/./b"), None);
    assert_eq!(refused("a.txt"), Some(PathProblem::NotAbsolute));
    assert_eq!(refused(""), Some(PathProblem::NotAbsolute));
    assert_eq!(refused("~/a"), Some(PathProblem::NotAbsolute));
    assert_eq!(refused("/a/../etc/passwd"), Some(PathProblem::DotDot));
    assert_eq!(refused("/a/.."), Some(PathProblem::DotDot));
    assert_eq!(refused("/.."), Some(PathProblem::DotDot));
    // `B://host/x` is an address to A, for a B named `http` or `https`.
    assert_eq!(refused("//evil.example/x"), Some(PathProblem::DoubleSlash));
    assert_eq!(refused("//"), Some(PathProblem::DoubleSlash));
    assert_eq!(refused("/a//b"), None, "only at the start");
    assert_eq!(refused("/a\0b"), Some(PathProblem::Nul));
    for control in [
        '\n', '\r', '\t', '\u{1b}', '\u{7f}', '\u{80}', '\u{85}', '\u{9f}',
    ] {
        assert_eq!(
            refused(&format!("/a{control}b")),
            Some(PathProblem::Control),
            "{:?}",
            control
        );
    }
    for bidi in [
        '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}',
        '\u{2068}', '\u{2069}', '\u{200e}', '\u{200f}', '\u{061c}',
    ] {
        assert!(is_bidi_control(bidi));
        assert_eq!(refused(&format!("/a{bidi}b")), Some(PathProblem::Bidi));
    }
    // Next to the list, not in it: ZWJ (emoji names), NBSP, the Arabic letters before U+061C.
    for fine in [
        '\u{200d}', '\u{a0}', '\u{061b}', '\u{2065}', '\u{206a}', '\u{a0}',
    ] {
        assert!(!is_bidi_control(fine), "{fine:?}");
        assert_eq!(refused(&format!("/a{fine}b")), None);
    }
    // 4 096 bytes, counted in bytes: 1 + 1 365 three-byte Hangul syllables = 4 096.
    let at_limit = format!("/{}", "가".repeat(1365));
    assert_eq!(at_limit.len(), MAX_PATH_BYTES);
    assert_eq!(refused(&at_limit), None);
    assert_eq!(refused(&format!("{at_limit}a")), Some(PathProblem::TooLong));
}

#[test]
fn a_refused_path_is_refused_by_the_builder_and_the_reader() {
    let bad = open(&["/ok", "/a/../b"], Flags::default());
    assert_eq!(bad.to_line(), Err(Refusal::Path(1, PathProblem::DotDot)));
    // JSON escapes are decoded before the rules: a bidi control, a NUL and a C1 control are caught.
    for (escaped, problem) in [
        ("/a\\u202eb", PathProblem::Bidi),
        ("/a\\u0000b", PathProblem::Nul),
        ("/a\\u0085b", PathProblem::Control),
        ("/a\\nb", PathProblem::Control),
        ("\\/..\\/x", PathProblem::DotDot),
        ("\\/\\/evil.example\\/x", PathProblem::DoubleSlash),
        ("a", PathProblem::NotAbsolute),
    ] {
        let line = format!(r#"{{"v":1,"op":"open","paths":["/ok","{escaped}"]}}"#);
        assert_eq!(
            parse_request(line.as_bytes()),
            Err(Refusal::Path(1, problem)),
            "{line}"
        );
    }
    assert_eq!(
        Refusal::Path(1, PathProblem::DotDot).to_string(),
        "file 2 holds a .. component"
    );
}

#[test]
fn the_flags_whitelist() {
    let read = |flags: &str| {
        parse_request(format!(r#"{{"v":1,"op":"open","paths":["/x"],"flags":{flags}}}"#).as_bytes())
    };
    assert_eq!(read("[]"), Ok(open(&["/x"], Flags::default())));
    assert_eq!(
        read(r#"["gui","hex"]"#),
        Ok(open(
            &["/x"],
            Flags {
                hex: true,
                gui: true
            }
        ))
    );
    for flag in [
        r#"["app"]"#,
        r#"["here"]"#,
        r#"["target"]"#,
        r#"["browser"]"#,
        r#"["--hex"]"#,
        r#"["HEX"]"#,
        r#"["hex","tui"]"#,
    ] {
        assert_eq!(read(flag), Err(Refusal::Flag), "{flag}");
    }
    assert_eq!(read("\"hex\""), Err(Refusal::Unreadable));
    assert_eq!(read("[1]"), Err(Refusal::Unreadable));
    assert_eq!(
        Flags {
            hex: true,
            gui: true
        }
        .args(),
        ["--gui", "--hex"]
    );
    assert!(Flags::default().args().is_empty());
}

#[test]
fn the_reader_is_strict() {
    let cases: [(&[u8], Refusal); 26] = [
        (b"", Refusal::Unreadable),
        (b"hello", Refusal::Unreadable),
        (b"[]", Refusal::Unreadable),
        (br#"{"v":1,"op":"hello"} {}"#, Refusal::Unreadable),
        (br#"{"v":1,"op":"hello",}"#, Refusal::Unreadable),
        (br#"{"v":1,"op":"hello","v":1}"#, Refusal::Unreadable),
        (br#"{"v":1.0,"op":"hello"}"#, Refusal::Unreadable),
        (br#"{"v":1e0,"op":"hello"}"#, Refusal::Unreadable),
        (br#"{"v":01,"op":"hello"}"#, Refusal::Unreadable),
        (br#"{"v":"1","op":"hello"}"#, Refusal::Unreadable),
        (br#"{"op":"hello"}"#, Refusal::Unreadable),
        (br#"{"v":1}"#, Refusal::Unreadable),
        (br#"{"v":2,"op":"hello"}"#, Refusal::Version(2)),
        (br#"{"v":1,"op":"exec"}"#, Refusal::Op),
        (br#"{"v":1,"op":"Open"}"#, Refusal::Op),
        (br#"{"v":1,"op":"hello","paths":["/x"]}"#, Refusal::Field),
        (br#"{"v":1,"op":"hello","flags":[]}"#, Refusal::Field),
        (
            br#"{"v":1,"op":"open","paths":["/x"],"env":{}}"#,
            Refusal::Field,
        ),
        (
            br#"{"v":1,"op":"open","paths":["/x"],"cwd":"/"}"#,
            Refusal::Field,
        ),
        (br#"{"v":1,"op":"open"}"#, Refusal::Unreadable),
        (br#"{"v":1,"op":"open","paths":"/x"}"#, Refusal::Unreadable),
        (br#"{"v":1,"op":"open","paths":[]}"#, Refusal::NoPaths),
        (
            br#"{"v":1,"op":"open","paths":[["/x"]]}"#,
            Refusal::Unreadable,
        ),
        // A raw control character and a lone surrogate are not JSON.
        (
            b"{\"v\":1,\"op\":\"open\",\"paths\":[\"/a\tb\"]}",
            Refusal::Unreadable,
        ),
        (
            br#"{"v":1,"op":"open","paths":["/a\ud800b"]}"#,
            Refusal::Unreadable,
        ),
        (
            b"{\"v\":1,\"op\":\"open\",\"paths\":[\"/\xff\"]}",
            Refusal::Unreadable,
        ),
    ];
    for (line, refusal) in cases {
        assert_eq!(
            parse_request(line),
            Err(refusal),
            "{}",
            String::from_utf8_lossy(line)
        );
    }
    // A pair of surrogates is one character.
    assert_eq!(
        parse_request("{\"v\":1,\"op\":\"open\",\"paths\":[\"/\\ud83d\\ude00\"]}".as_bytes()),
        Ok(open(&["/\u{1f600}"], Flags::default()))
    );
    // Depth is bounded: a deep nest is refused, not followed.
    let deep = format!(
        r#"{{"v":1,"op":"open","paths":{}"/x"{}}}"#,
        "[".repeat(2000),
        "]".repeat(2000)
    );
    assert_eq!(parse_request(deep.as_bytes()), Err(Refusal::Unreadable));
    // Seventeen paths: refused whatever the paths.
    let seventeen = format!(
        r#"{{"v":1,"op":"open","paths":[{}]}}"#,
        vec!["\"/x\""; 17].join(",")
    );
    assert_eq!(
        parse_request(seventeen.as_bytes()),
        Err(Refusal::TooManyPaths)
    );
    let paths: Vec<String> = (0..17).map(|i| format!("/{i}")).collect();
    let request = Request::Open {
        paths,
        flags: Flags::default(),
    };
    assert_eq!(request.to_line(), Err(Refusal::TooManyPaths));
    let none = Request::Open {
        paths: Vec::new(),
        flags: Flags::default(),
    };
    assert_eq!(none.to_line(), Err(Refusal::NoPaths));
}

#[test]
fn refusals_are_fixed_sentences() {
    let sentences = [
        (Refusal::TooLong, "the request is longer than 8 KiB"),
        (
            Refusal::Unreadable,
            "the request is not a line this sopen reads",
        ),
        (
            Refusal::Version(2),
            "the request is protocol v2 and this sopen reads v1 — update one of them",
        ),
        (Refusal::Op, "only hello and open are asked of this sopen"),
        (
            Refusal::Field,
            "the request has a field this sopen does not take",
        ),
        (Refusal::NoPaths, "the request names no file"),
        (Refusal::TooManyPaths, "more than 16 files in one request"),
        (Refusal::Flag, "the only flags are hex and gui"),
        (
            Refusal::Path(0, PathProblem::NotAbsolute),
            "file 1 is not an absolute path",
        ),
        (
            Refusal::Path(2, PathProblem::TooLong),
            "file 3 is longer than 4096 bytes",
        ),
        (Refusal::Path(0, PathProblem::Nul), "file 1 holds a NUL"),
        (
            Refusal::Path(0, PathProblem::Control),
            "file 1 holds a control character",
        ),
        (
            Refusal::Path(0, PathProblem::Bidi),
            "file 1 holds a bidi control",
        ),
        (
            Refusal::Path(0, PathProblem::NotUtf8),
            "file 1 is not UTF-8",
        ),
        (
            Refusal::Busy,
            "4 opens from this session are still running — close one of their windows first",
        ),
        (
            Refusal::Rate,
            "more than 30 opens in a minute — wait a moment",
        ),
        (
            Refusal::NoSuchFile {
                on: "laptop".to_string(),
            },
            "no such file on laptop",
        ),
    ];
    for (refusal, sentence) in sentences {
        assert_eq!(refusal.to_string(), sentence);
    }
}

#[test]
fn answers_are_one_line_each_and_b_reads_them() {
    let hello = Answer::Hello {
        label: "studio".to_string(),
        started: 1_764_600_000,
    };
    assert_eq!(
        hello.to_line(),
        "{\"label\":\"studio\",\"started\":1764600000}\n"
    );
    assert_eq!(Answer::Started.to_line(), "{\"started\":true}\n");
    assert_eq!(
        Answer::Refused("no such file on \"b\"".to_string()).to_line(),
        "{\"ok\":false,\"msg\":\"no such file on \\\"b\\\"\"}\n"
    );
    assert_eq!(Answer::Ended(3).to_line(), "{\"ended\":3}\n");
    let strip = |answer: &Answer| answer.to_line().trim_end().as_bytes().to_vec();
    assert_eq!(
        parse_hello(&strip(&hello)),
        Some(("studio".to_string(), 1_764_600_000))
    );
    for answer in [
        Answer::Started,
        Answer::Refused("x".to_string()),
        Answer::Ended(0),
        Answer::Ended(143),
    ] {
        assert_eq!(parse_open_answer(&strip(&answer)), Some(answer));
    }
    // A newer A's extra fields are passed over; what is not an answer is None.
    assert_eq!(
        parse_hello(br#"{"label":"a","started":5,"pid":9}"#),
        Some(("a".to_string(), 5))
    );
    assert_eq!(
        parse_open_answer(br#"{"started":true,"pid":9}"#),
        Some(Answer::Started)
    );
    for bad in [
        &br#"{"label":"a"}"#[..],
        br#"{"label":"","started":5}"#,
        "{\"label\":\"a\\u202eb\",\"started\":5}".as_bytes(),
        br#"{"label":"a\nb","started":5}"#,
        br#"{"label":"a","started":-5}"#,
        b"",
        b"not json",
    ] {
        assert_eq!(parse_hello(bad), None, "{}", String::from_utf8_lossy(bad));
    }
    for bad in [
        &br#"{"started":false}"#[..],
        br#"{"ok":true}"#,
        br#"{"ok":false}"#,
        br#"{"ended":"0"}"#,
        br#"{}"#,
    ] {
        assert_eq!(
            parse_open_answer(bad),
            None,
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
    assert!(check_label("studio"));
    assert!(check_label(&"a".repeat(255)));
    assert!(!check_label(&"a".repeat(256)));
    assert!(!check_label(""));
    assert!(!check_label("a\u{1b}b"));
}

#[test]
fn lines_are_read_one_at_a_time_and_what_follows_is_kept() {
    // `started` and `ended` in one write: two lines from one buffer.
    let mut reader = BufReader::new(Cursor::new(b"{\"started\":true}\n{\"ended\":0}\n".to_vec()));
    assert_eq!(
        read_line(&mut reader, MAX_REQUEST).unwrap(),
        Line::Line(b"{\"started\":true}".to_vec())
    );
    assert_eq!(
        read_line(&mut reader, MAX_REQUEST).unwrap(),
        Line::Line(b"{\"ended\":0}".to_vec())
    );
    assert_eq!(read_line(&mut reader, MAX_REQUEST).unwrap(), Line::End);
    // The cap counts the bytes before `\n`.
    let mut exact = vec![b'x'; 10];
    exact.push(b'\n');
    exact.extend_from_slice(b"tail");
    let mut reader = BufReader::new(Cursor::new(exact));
    assert_eq!(
        read_line(&mut reader, 10).unwrap(),
        Line::Line(vec![b'x'; 10])
    );
    assert_eq!(
        read_line(&mut reader, 10).unwrap(),
        Line::Line(b"tail".to_vec())
    );
    let mut over = BufReader::new(Cursor::new(vec![b'x'; 11]));
    assert_eq!(read_line(&mut over, 10).unwrap(), Line::TooLong);
    let mut over_with_end = BufReader::new(Cursor::new(b"xxxxxxxxxxx\n".to_vec()));
    assert_eq!(read_line(&mut over_with_end, 10).unwrap(), Line::TooLong);
}

#[test]
fn ended_codes_and_what_b_says_for_them() {
    use std::os::unix::process::ExitStatusExt as _;
    assert_eq!(ended_code(ExitStatus::from_raw(0)), 0);
    assert_eq!(ended_code(ExitStatus::from_raw(3 << 8)), 3);
    // Killed by SIGTERM (15): 128 + 15, as a shell says it.
    assert_eq!(ended_code(ExitStatus::from_raw(15)), 143);
    for (ended, exit) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 3),
        (4, 1),
        (127, 1),
        (130, 1),
        (143, 1),
        (-1, 1),
        (i64::MAX, 1),
    ] {
        assert_eq!(exit_code(ended), exit, "{ended}");
    }
    assert_eq!(ended_line("studio", 0), "opened on studio");
    assert_eq!(
        ended_line("studio", 3),
        "sopen on studio ended with status 3"
    );
    assert_eq!(
        ended_line("studio", 143),
        "sopen on studio ended with status 143 (signal 15?)"
    );
}

#[test]
fn socket_names_and_run_dirs() {
    assert_eq!(session::socket_name(0xab), "00000000000000ab.sock");
    assert!(session::is_socket_name(&session::socket_name(u64::MAX)));
    for good in ["0123456789abcdef.sock", "ffffffffffffffff.sock"] {
        assert!(session::is_socket_name(good), "{good}");
    }
    for bad in [
        "0123456789ABCDEF.sock",
        "0123456789abcde.sock",
        "0123456789abcdef0.sock",
        "0123456789abcdeg.sock",
        "0123456789abcdef.sock2",
        ".0123456789abcdef.sock",
        "0123456789abcdef.SOCK",
        "rev-0123456789abcdef.sock",
        "",
    ] {
        assert!(!session::is_socket_name(bad), "{bad}");
    }
    let home = Path::new("/home/u");
    assert_eq!(
        session::run_dirs(Some(Path::new("/run/user/1000")), Some(home), 1000),
        [
            PathBuf::from("/run/user/1000/sopen"),
            PathBuf::from("/home/u/.sopen/run"),
            PathBuf::from("/tmp/sopen-1000"),
        ]
    );
    assert_eq!(
        session::run_dirs(Some(Path::new("")), Some(Path::new("rel")), 7),
        [PathBuf::from("/tmp/sopen-7")]
    );
    assert_eq!(
        session::run_dirs(None, None, 7),
        [PathBuf::from("/tmp/sopen-7")]
    );
    // 100 bytes for `<dir>/<16 hex>.sock`: 21 for the name and 1 for the slash leave 78.
    assert!(session::socket_fits(Path::new(&format!(
        "/{}",
        "d".repeat(77)
    ))));
    assert!(!session::socket_fits(Path::new(&format!(
        "/{}",
        "d".repeat(78)
    ))));
}

#[test]
fn the_launcher_carries_its_marker_and_quotes_the_client() {
    let script = session::launcher_script("/home/u/.local/share/sopen/remote/0123abcd4567/sopen");
    let lines: Vec<&str> = script.lines().collect();
    assert_eq!(lines[0], "#!/bin/sh");
    assert_eq!(lines[1], session::LAUNCHER_MARKER);
    assert!(script.ends_with('\n'));
    assert!(
        script.contains("SOPEN_REMOTE_HOP=1\nexport SOPEN_REMOTE_HOP\n"),
        "{script}"
    );
    assert!(
        script.contains("exec '/home/u/.local/share/sopen/remote/0123abcd4567/sopen' \"$@\"\n"),
        "{script}"
    );
    let odd = session::launcher_script("/home/it's me/sopen");
    assert!(
        odd.contains(r#"exec '/home/it'\''s me/sopen' "$@""#),
        "{odd}"
    );
}

/// The candidates after `PATH` are `forward.rs`'s `INSTALL_PATHS`, the folders `--target` looks
/// in (16 §3.2): read from the app's source, so the two lists cannot drift apart.
#[test]
fn install_candidates_are_the_ones_target_looks_in() {
    let source = include_str!("../../../src/forward.rs");
    let start = source
        .find("pub const INSTALL_PATHS: &str = \"")
        .expect("forward.rs has INSTALL_PATHS")
        + "pub const INSTALL_PATHS: &str = \"".len();
    let end = start + source[start..].find("\";").unwrap();
    // The literal's line continuation (`\` + newline + indent) and its `\"`.
    let mut words = String::new();
    let mut rest = &source[start..end];
    while let Some(i) = rest.find('\\') {
        words.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(stripped) = after.strip_prefix('\n') {
            rest = stripped.trim_start();
        } else {
            words.push_str(&after[..1]);
            rest = &after[1..];
        }
    }
    words.push_str(rest);
    let theirs: Vec<String> = words
        .split_whitespace()
        .map(|w| w.trim_matches('"').replace("$HOME", "/home/u"))
        .collect();
    let ours: Vec<String> = session::install_candidates(Some(Path::new("/home/u")))
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    assert_eq!(ours, theirs);
    assert_eq!(theirs.len(), 5);
    assert_eq!(
        session::install_candidates(None),
        [
            PathBuf::from("/opt/homebrew/bin/sopen"),
            PathBuf::from("/usr/local/bin/sopen"),
            PathBuf::from("/home/linuxbrew/.linuxbrew/bin/sopen"),
        ]
    );
}

#[test]
fn what_b_says() {
    assert_eq!(
        session::only_this_machine("studio"),
        "this sopen opens only this machine's files and addresses on its own loopback (on studio)"
    );
    // B's real sopen (SS-real): the client's sentence and `--here` as the way to do it on B.
    assert_eq!(
        session::only_this_machine_here("studio"),
        "this sopen opens only this machine's files and addresses on its own loopback (on studio) \
         — sopen --here opens it on this machine"
    );
    assert_eq!(
        session::no_browser_through("studio"),
        "--browser does not go through the session to studio, which shows an address only in \
         sopen's own window — sopen --here --browser opens it on this machine"
    );
    assert_eq!(
        session::opened_address("http://127.0.0.1:8/", "studio"),
        "opened http://127.0.0.1:8/ on studio"
    );
    assert!(session::no_app_through("studio").contains("sopen --here --app"));
    assert!(session::ORIGIN_NOT_A_SOURCE.starts_with("origin:path is not a source"));
    assert!(session::ORIGIN_NO_SWITCH.contains("--here switches on this machine"));
    assert_eq!(
        session::not_answering(Some("studio")),
        "the sopen ssh session to studio is not answering — try again, or use --here to open it \
         on this machine"
    );
    assert!(session::not_answering(None).starts_with("this sopen ssh session is not answering"));
    assert_eq!(
        session::several_origins(&["a".to_string(), "b".to_string()]),
        "sopen ssh sessions from several machines reach this host (a, b) — SOPEN_ORIGIN=<label> picks one"
    );
}

#[test]
fn the_app_marker_is_put_together_at_run_time() {
    assert_eq!(
        session::app_marker(),
        b"sopen-app: the sopen application itself, a real sopen to its remote clients"
    );
}
