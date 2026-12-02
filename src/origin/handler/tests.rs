//! SS-4 (16 §8): A's handler against a stand-in sopen — the whitelist, the path rules, the
//! limits, the child's words, environment, session and log, `ended` with fixed sentences only,
//! and B's Ctrl+C leaving A's window. No window opens: the child is a script.

use super::*;
use crate::remote::LocalFs;
use origin_proto::{parse_hello, parse_open_answer};
use std::io::BufRead as _;

/// How long a wait for an event may take before the test gives up: a ceiling for a hang only.
const HANG_GUARD: Duration = Duration::from_secs(60);

struct Fixture {
    tmp: tempfile::TempDir,
    handler: Arc<Handler>,
}

impl Fixture {
    fn dir(&self) -> &Path {
        self.tmp.path()
    }

    /// A file on "B" (this machine's disk, read through `LocalFs`).
    fn file(&self, name: &str) -> String {
        let path = self.dir().join("b").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
        path.to_str().unwrap().to_string()
    }

    /// Lets every held child end.
    fn release(&self) {
        let _ = std::fs::remove_file(self.dir().join("hold"));
    }

    fn hold(&self) {
        std::fs::write(self.dir().join("hold"), b"").unwrap();
    }

    /// The records the stand-in left, one per child (`<pid>.argv`), once `n` are there.
    fn records(&self, n: usize) -> Vec<(Vec<String>, String, bool)> {
        let until = Instant::now() + HANG_GUARD;
        loop {
            let mut found: Vec<PathBuf> = std::fs::read_dir(self.dir().join("rec"))
                .unwrap()
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "done"))
                .collect();
            if found.len() >= n {
                found.sort();
                return found
                    .iter()
                    .map(|done| {
                        let base = done.with_extension("");
                        let argv = std::fs::read_to_string(base.with_extension("argv")).unwrap();
                        let env = std::fs::read_to_string(base.with_extension("env")).unwrap();
                        // `setsid`: the leader of a process group of its own.
                        let session =
                            std::fs::read_to_string(base.with_extension("session")).unwrap();
                        let ids: Vec<&str> = session.split_whitespace().collect();
                        let own = ids.len() == 2 && ids[0] == ids[1];
                        (argv.lines().map(str::to_string).collect(), env, own)
                    })
                    .collect();
            }
            assert!(Instant::now() < until, "{n} children did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A handler for `dest` whose children are a stand-in: it records its words, the control
/// variable and its session under `rec/<pid>.*`, prints a line naming A's state folder (which
/// must never reach B), holds while `hold` exists, and exits with the code in `code` (0 without
/// one).
fn fixture(dest: &str) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    std::fs::create_dir_all(d.join("rec")).unwrap();
    std::fs::create_dir_all(d.join("state")).unwrap();
    let program = d.join("sopen");
    crate::testutil::write_stub(
        &program,
        format!(
            "#!/bin/sh\n\
             for a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{d}/rec/'$$.argv\n\
             printf '%s' \"${CONTROL_ENV}\" > '{d}/rec/'$$.env\n\
             printf '%s %s' $$ \"$(ps -o pgid= -p $$ | tr -d ' ')\" > '{d}/rec/'$$.session\n\
             : > '{d}/rec/'$$.done\n\
             echo \"private: {d}/state\"\n\
             while [ -e '{d}/hold' ]; do sleep 0.05; done\n\
             echo 'after the hold'\n\
             exit $(cat '{d}/code' 2>/dev/null || echo 0)\n",
            d = d.display()
        ),
    );
    let fs: Box<dyn RemoteFs + Send> = Box::new(LocalFs::new());
    let handler = Arc::new(Handler::new(
        "a-label".into(),
        1234,
        dest.into(),
        d.join("state"),
        PathBuf::from("/s/cm-ctl"),
        program,
        Arc::new(Mutex::new(fs)),
    ));
    Fixture { tmp, handler }
}

/// B's side of one connection: the request sent, the connection handled on a thread.
struct Asked {
    reader: BufReader<UnixStream>,
    thread: std::thread::JoinHandle<()>,
}

fn ask(handler: &Arc<Handler>, request: &[u8]) -> Asked {
    let (b, a) = UnixStream::pair().unwrap();
    let handler = handler.clone();
    let thread = std::thread::spawn(move || connection(&handler, &a));
    // On a thread of its own: a request past the socket's buffer is read only in part (the
    // handler stops at its cap), and the rest of the write fails once A has closed.
    let writer = b.try_clone().unwrap();
    let request = request.to_vec();
    std::thread::spawn(move || {
        let _ = (&writer).write_all(&request);
    });
    Asked {
        reader: BufReader::new(b),
        thread,
    }
}

impl Asked {
    /// A's next line, `None` at the end.
    fn line(&mut self) -> Option<String> {
        let mut line = String::new();
        match self.reader.read_line(&mut line).unwrap() {
            0 => None,
            _ => Some(line.trim_end().to_string()),
        }
    }

    fn answer(&mut self) -> Option<Answer> {
        let line = self.line()?;
        Some(parse_open_answer(line.as_bytes()).unwrap_or_else(|| panic!("{line}")))
    }

    fn end(self) {
        self.thread.join().unwrap();
    }
}

fn open_line(paths: &[&str], flags: &[&str]) -> String {
    let words = |items: &[&str]| {
        items
            .iter()
            .map(|p| format!("\"{p}\""))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"v\":1,\"op\":\"open\",\"paths\":[{}],\"flags\":[{}]}}\n",
        words(paths),
        words(flags)
    )
}

#[test]
fn ss4_hello_is_the_label_and_the_start() {
    let f = fixture("box");
    let mut asked = ask(&f.handler, b"{\"v\":1,\"op\":\"hello\"}\n");
    let line = asked.line().unwrap();
    assert_eq!(
        parse_hello(line.as_bytes()),
        Some(("a-label".to_string(), 1234))
    );
    assert_eq!(asked.line(), None);
    asked.end();
}

/// 16 §7: what B may ask is the whitelist — every other request gets its fixed sentence and
/// starts nothing.
#[test]
fn ss4_the_whitelist_and_the_path_rules_refuse_with_fixed_sentences() {
    let f = fixture("box");
    let file = f.file("a.txt");
    let many: Vec<String> = (0..17).map(|_| file.clone()).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let long = format!(
        "{{\"v\":1,\"op\":\"hello\",\"x\":\"{}\"}}\n",
        "a".repeat(9000)
    );
    let cases: Vec<(String, String)> = vec![
        (
            "{\"v\":1,\"op\":\"exec\"}\n".into(),
            Refusal::Op.to_string(),
        ),
        (
            "{\"v\":1,\"op\":\"open\",\"paths\":[\"/a\"],\"env\":{}}\n".into(),
            Refusal::Field.to_string(),
        ),
        (open_line(&[&file], &["app"]), Refusal::Flag.to_string()),
        (open_line(&[&file], &["target"]), Refusal::Flag.to_string()),
        (
            open_line(&["relative"], &[]),
            Refusal::Path(0, origin_proto::PathProblem::NotAbsolute).to_string(),
        ),
        (
            open_line(&["/b/../etc/passwd"], &[]),
            Refusal::Path(0, origin_proto::PathProblem::DotDot).to_string(),
        ),
        (open_line(&many, &[]), Refusal::TooManyPaths.to_string()),
        (long, Refusal::TooLong.to_string()),
        (
            "{\"v\":2,\"op\":\"hello\"}\n".into(),
            Refusal::Version(2).to_string(),
        ),
        ("not json\n".into(), Refusal::Unreadable.to_string()),
        (
            open_line(&["/no/such/file"], &[]),
            "no such file on box".into(),
        ),
    ];
    for (request, sentence) in cases {
        let mut asked = ask(&f.handler, request.as_bytes());
        assert_eq!(
            asked.answer(),
            Some(Answer::Refused(sentence.clone())),
            "{request}"
        );
        assert_eq!(asked.line(), None, "{request}");
        asked.end();
    }
    assert_eq!(f.handler.alive(), 0);
    assert_eq!(std::fs::read_dir(f.dir().join("rec")).unwrap().count(), 0);
}

/// 16 §6: the child's words, its control path, its own session and its log; `ended` relays the
/// code and nothing of the child's output.
#[test]
fn ss4_the_child_and_ended() {
    let f = fixture("me@box");
    let file = f.file("dir/a b.png");
    std::fs::write(f.dir().join("code"), b"3").unwrap();
    let mut asked = ask(&f.handler, open_line(&[&file], &["hex", "gui"]).as_bytes());
    assert_eq!(asked.answer(), Some(Answer::Started));
    assert_eq!(asked.answer(), Some(Answer::Ended(3)));
    assert_eq!(asked.line(), None, "only the code reaches B");
    asked.end();
    let records = f.records(1);
    let (argv, env, own) = &records[0];
    assert_eq!(
        argv,
        &[
            "--here",
            "--from-origin",
            "me@box",
            "--gui",
            "--hex",
            "--",
            &format!("me@box:{file}")
        ]
    );
    assert_eq!(env, "/s/cm-ctl");
    assert!(own, "the child runs in a session of its own");
    // Its output went to its own log, 0600.
    let logs: Vec<PathBuf> = std::fs::read_dir(f.dir().join("state"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(logs.len(), 1, "{logs:?}");
    let name = logs[0].file_name().unwrap().to_str().unwrap().to_string();
    assert!(
        name.starts_with("origin-") && name.ends_with(".log"),
        "{name}"
    );
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&logs[0]).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let log = std::fs::read_to_string(&logs[0]).unwrap();
    assert!(log.contains("private: "), "{log}");
    assert_eq!(f.handler.alive(), 0);
}

/// Several paths: a child each, `ended` once they all have, the first failure's code.
#[test]
fn ss4_several_paths_are_a_child_each() {
    let f = fixture("box");
    let (a, b) = (f.file("a"), f.file("b"));
    let mut asked = ask(&f.handler, open_line(&[&a, &b], &[]).as_bytes());
    assert_eq!(asked.answer(), Some(Answer::Started));
    assert_eq!(asked.answer(), Some(Answer::Ended(0)));
    asked.end();
    let mut sources: Vec<String> = f
        .records(2)
        .into_iter()
        .map(|(argv, ..)| argv.last().unwrap().clone())
        .collect();
    sources.sort();
    assert_eq!(sources, [format!("box:{a}"), format!("box:{b}")]);
}

/// B's Ctrl+C (the connection closed) leaves A's child — its window — running; the child ends
/// when it ends, its output in its log, and its place is given back.
#[test]
fn ss4_b_leaving_never_ends_the_child() {
    let f = fixture("box");
    f.hold();
    let file = f.file("a");
    let mut asked = ask(&f.handler, open_line(&[&file], &[]).as_bytes());
    assert_eq!(asked.answer(), Some(Answer::Started));
    f.records(1);
    let Asked { reader, thread } = asked;
    drop(reader);
    assert_eq!(f.handler.alive(), 1, "the child is still there");
    f.release();
    thread.join().unwrap();
    assert_eq!(f.handler.alive(), 0);
    let log = std::fs::read_dir(f.dir().join("state"))
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .next()
        .unwrap();
    assert!(log.contains("after the hold"), "{log}");
}

/// 16 §7: at most four children alive; the fifth open is refused, and taken again once one ends.
#[test]
fn ss4_at_most_four_children_alive() {
    let f = fixture("box");
    f.hold();
    let file = f.file("a");
    let held: Vec<Asked> = (0..4)
        .map(|_| {
            let mut asked = ask(&f.handler, open_line(&[&file], &[]).as_bytes());
            assert_eq!(asked.answer(), Some(Answer::Started));
            asked
        })
        .collect();
    let mut fifth = ask(&f.handler, open_line(&[&file], &[]).as_bytes());
    assert_eq!(
        fifth.answer(),
        Some(Answer::Refused(Refusal::Busy.to_string()))
    );
    fifth.end();
    // Two paths when three are alive: refused whole.
    f.release();
    for mut asked in held {
        assert_eq!(asked.answer(), Some(Answer::Ended(0)));
        asked.end();
    }
    assert_eq!(f.handler.alive(), 0);
}

/// 16 §7: at most 30 opens in any minute, a request's paths one each.
#[test]
fn ss4_at_most_thirty_opens_a_minute() {
    let f = fixture("box");
    let t0 = Instant::now();
    for _ in 0..15 {
        f.handler.take(2, t0).unwrap();
        f.handler.release(2);
    }
    assert_eq!(f.handler.take(1, t0), Err(Refusal::Rate));
    assert_eq!(
        f.handler.take(1, t0 + Duration::from_secs(59)),
        Err(Refusal::Rate)
    );
    f.handler.take(1, t0 + Duration::from_secs(60)).unwrap();
    f.handler.release(1);
    // Five at once is past the four alive whatever the minute holds.
    assert_eq!(
        f.handler.take(5, t0 + Duration::from_secs(120)),
        Err(Refusal::Busy)
    );
}

/// 16 §7: a request is read within 2 s — a peer that sends nothing gets nothing, and the
/// connection is let go.
#[test]
fn ss4_a_request_that_does_not_come_in_time_is_let_go() {
    let f = fixture("box");
    let (b, a) = UnixStream::pair().unwrap();
    let handler = f.handler.clone();
    let started = Instant::now();
    let thread = std::thread::spawn(move || connection(&handler, &a));
    thread.join().unwrap();
    assert!(started.elapsed() >= REQUEST_READ_TIMEOUT);
    let mut rest = Vec::new();
    (&b).read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
}

/// 16 §6: the logs past the newest twenty go, unless a live child holds one.
#[test]
fn the_logs_past_twenty_go_unless_held() {
    let tmp = tempfile::tempdir().unwrap();
    for ms in 0..25u32 {
        std::fs::write(tmp.path().join(format!("origin-{ms:013}-aa.log")), b"").unwrap();
    }
    std::fs::write(tmp.path().join("origin-x.log"), b"").unwrap();
    let log = std::fs::File::open(tmp.path().join("origin-0000000000001-aa.log")).unwrap();
    assert!(
        crate::origin::hold_log(log),
        "held as a live child holds it"
    );
    sweep_logs(tmp.path(), KEEP_LOGS);
    let mut left: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left.len(), 22, "{left:?}");
    assert!(left.contains(&"origin-0000000000001-aa.log".to_string()));
    assert!(
        left.contains(&"origin-x.log".to_string()),
        "not a log of ours"
    );
    assert!(!left.contains(&"origin-0000000000000-aa.log".to_string()));
    assert!(left.contains(&"origin-0000000000024-aa.log".to_string()));
}
