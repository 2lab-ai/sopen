//! X7-screen (10 §8 "A remote screen", T12): the screen in force and where it came from — the
//! whole table of `SOPEN_SCREEN`, the config's `screen` and the ssh variables; the help's lines;
//! the status row at start through the backend's terminal (a key puts it away, a line told from
//! outside comes first, a receipt run does not say it); the in-process switch and back (not said
//! again, the help still naming it); kept in the terminal's context while it is held.

use super::*;
use crate::config::Screen::{Local, Remote};
use screen::{From, InForce};

/// `pick`'s line, or `error: …`: `variable` (`SOPEN_SCREEN`), the config's `screen` (`config`:
/// its error, when it is one), `connection` (`SSH_CONNECTION`) and `tty` (`SSH_TTY`).
fn said(
    variable: Option<&str>,
    config: std::result::Result<Option<crate::config::Screen>, &str>,
    connection: Option<&str>,
    tty: Option<&str>,
) -> String {
    let config = || config.map_err(|e| anyhow::anyhow!("{e}"));
    match screen::pick(variable, config, connection, tty) {
        Ok(s) => s.line(),
        Err(e) => format!("error: {e:#}"),
    }
}

const SSH_CONNECTION: &str = "screen: remote (SSH_CONNECTION)";
const SSH_TTY: &str = "screen: remote (SSH_TTY)";
const LOCAL: &str = "screen: local (no SSH_CONNECTION, SSH_TTY)";
const VARIABLE_REMOTE: &str = "screen: remote (SOPEN_SCREEN)";
const VARIABLE_LOCAL: &str = "screen: local (SOPEN_SCREEN)";
const CONFIG_REMOTE: &str = "screen: remote (the config's screen)";
const CONFIG_LOCAL: &str = "screen: local (the config's screen)";

/// The whole table (10 §8, T12): `SSH_CONNECTION`, then `SSH_TTY`, else local — an empty value
/// unset; the config's `screen` over them; `SOPEN_SCREEN` over the config (whose file is then not
/// read: its error is none), empty unset, a word it does not know an error.
#[test]
fn x7_screen_the_whole_table() {
    let (c, t) = (Some("client 50000 server 22"), Some("/dev/pts/3"));
    let (empty, none) = (Some(""), None);
    let ssh = [
        (c, none, SSH_CONNECTION),
        (none, t, SSH_TTY),
        (c, t, SSH_CONNECTION),
        (none, none, LOCAL),
        (empty, none, LOCAL),
        (none, empty, LOCAL),
        (empty, empty, LOCAL),
        (empty, t, SSH_TTY),
        (c, empty, SSH_CONNECTION),
    ];
    for (connection, tty, want) in ssh {
        let got = said(None, Ok(None), connection, tty);
        assert_eq!(got, want, "SSH_CONNECTION {connection:?}, SSH_TTY {tty:?}");
        // SOPEN_SCREEN empty is unset.
        assert_eq!(said(Some(""), Ok(None), connection, tty), want);
        // The config's over them, each word; SOPEN_SCREEN's over the config, each word.
        assert_eq!(said(None, Ok(Some(Local)), connection, tty), CONFIG_LOCAL);
        assert_eq!(said(None, Ok(Some(Remote)), connection, tty), CONFIG_REMOTE);
        assert_eq!(
            said(Some(""), Ok(Some(Local)), connection, tty),
            CONFIG_LOCAL
        );
        for (word, config) in [("local", Remote), ("remote", Local)] {
            let line = match word {
                "local" => VARIABLE_LOCAL,
                _ => VARIABLE_REMOTE,
            };
            assert_eq!(said(Some(word), Ok(Some(config)), connection, tty), line);
            assert_eq!(said(Some(word), Ok(None), connection, tty), line);
            let wrong = Err("config.toml: line 1: unknown variant `far`");
            assert_eq!(said(Some(word), wrong, connection, tty), line, "not read");
        }
    }
    for bad in ["far", "Remote", "LOCAL", " local"] {
        assert_eq!(
            said(Some(bad), Ok(Some(Local)), None, None),
            format!("error: SOPEN_SCREEN must be local or remote (got '{bad}')")
        );
    }
    let wrong = Err("config.toml: line 1: unknown variant `far`");
    assert_eq!(
        said(None, wrong, c, None),
        "error: config.toml: line 1: unknown variant `far`"
    );
    assert_eq!(
        said(Some(""), wrong, c, None),
        "error: config.toml: line 1: unknown variant `far`"
    );
    let remote = |from| InForce {
        screen: Remote,
        from,
    };
    assert!(remote(From::SshTty).remote());
    assert!(!InForce {
        screen: Local,
        from: From::Nothing
    }
    .remote());
}

/// The config's half at start, through its file (`config::screen_at`): its `screen` read, each
/// word; its wrong value an error naming the file; a file wrong elsewhere — another key, a wrong
/// `pictures` — starts, its `screen` kept where it reads, else the ssh variables say.
#[test]
fn x7_screen_from_the_file_wrong_elsewhere_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("config.toml");
    let c = Some("client 50000 server 22");
    let read = |c: Option<&str>| {
        let config = || crate::config::screen_at(&file);
        screen::pick(None, config, c, None).map(|s| s.line())
    };
    assert_eq!(read(c).unwrap(), SSH_CONNECTION, "no file");
    let cases = [
        ("screen = \"remote\"\n", None, CONFIG_REMOTE),
        ("screen = \"local\"\n", c, CONFIG_LOCAL),
        ("colour = \"red\"\n", c, SSH_CONNECTION),
        ("colour = \"red\"\n", None, LOCAL),
        ("colour = \"red\"\nscreen = \"local\"\n", c, CONFIG_LOCAL),
        (
            "pictures = \"tmux\"\nscreen = \"remote\"\n",
            None,
            CONFIG_REMOTE,
        ),
        ("pictures = \"tmux\"\n", c, SSH_CONNECTION),
        ("target = \n", None, LOCAL),
    ];
    for (text, connection, want) in cases {
        std::fs::write(&file, text).unwrap();
        assert_eq!(read(connection).unwrap(), want, "{text:?}");
    }
    for bad in ["screen = \"far\"\n", "colour = \"red\"\nscreen = 2\n"] {
        std::fs::write(&file, bad).unwrap();
        let e = format!("{:#}", read(c).unwrap_err());
        assert!(
            e.starts_with(&format!("{}: line ", file.display())),
            "{bad:?}: {e}"
        );
    }
}

/// The screen of `from` with its value.
fn in_force(screen: crate::config::Screen, from: From) -> InForce {
    InForce { screen, from }
}

/// Every source's line: the help's and the status row's words.
fn every_source() -> [(InForce, &'static str); 5] {
    [
        (in_force(Remote, From::SshConnection), SSH_CONNECTION),
        (in_force(Remote, From::SshTty), SSH_TTY),
        (in_force(Local, From::Nothing), LOCAL),
        (in_force(Remote, From::Variable), VARIABLE_REMOTE),
        (in_force(Local, From::Config), CONFIG_LOCAL),
    ]
}

/// F1's help in an 80 × 24 terminal on the file list, scrolled to its end: its last two lines are
/// the pictures' and then the screen's, each whole on its row, for every source; with no screen
/// (a test's backend, or a window) the pictures' alone, as before. Every line the screen can say
/// fits the narrowest words column a page has at 80 columns: 80 less the box's 8, the widest key
/// column's 28 (`help::KEYS`) and the 2 between — 42 (the file list's is 43).
#[test]
fn x7_screen_the_helps_line_after_the_pictures_whole_in_80_columns() {
    let every = [
        SSH_CONNECTION,
        SSH_TTY,
        LOCAL,
        VARIABLE_REMOTE,
        VARIABLE_LOCAL,
        CONFIG_REMOTE,
        CONFIG_LOCAL,
    ];
    for line in every {
        assert!(cells::width(line) <= 80 - 8 - 28 - 2, "{line:?}");
    }
    let lines = every_source().map(|(s, line)| (Some(s), Some(line)));
    for (screen, line) in lines.into_iter().chain([(None, None)]) {
        let fx = fixture(0);
        let (mut b, tape, bytes) = backend(&fx, 80, 24, false);
        b.screen_in_force = screen;
        let events = [plain(KeyCode::F(1)), plain(KeyCode::End)];
        tape.0.borrow_mut().events.extend(events);
        tape.0.borrow_mut().stop = Some(libc::SIGTERM);
        let mut win = Shared(fx.b.clone());
        let mut no_switch = |_: &mut Backend<Tape, Bytes>| -> io::Result<Option<String>> {
            panic!("no switch in this test")
        };
        let end = b.run(&mut win, &mut no_switch).unwrap();
        assert_eq!(end, End::Signal(libc::SIGTERM));
        let vt = bytes.last_screen(80, 24);
        let rows: Vec<String> = (0..24).map(|y| vt.row(y)).collect();
        let pictures = rows
            .iter()
            .position(|r| r.contains("pictures: blocks (no answer)"));
        let pictures = pictures.unwrap_or_else(|| panic!("{}", vt.text()));
        let next = &rows[pictures + 1];
        match line {
            Some(line) => assert!(next.contains(line), "{line:?} whole:\n{}", vt.text()),
            None => assert!(!next.contains("screen:"), "{}", vt.text()),
        }
        assert!(
            rows.iter().all(|r| r.matches("screen:").count() <= 1),
            "{}",
            vt.text()
        );
    }
}

/// The status row at start (10 §8): after the first pass the screen's line is on it — the row
/// above the F-key row, where the backend's lines go — and kept in the terminal's context; a key
/// puts the line away, as any line of the backend's; the context keeps the screen.
#[test]
fn x7_screen_the_status_row_at_start_until_a_key() {
    for (screen, line) in every_source() {
        let fx = fixture(0);
        let (mut b, _tape, bytes) = backend(&fx, 100, 30, false);
        b.screen_in_force = Some(screen);
        let mut win = Shared(fx.b.clone());
        assert_eq!(screen::of(&b.ctx), None, "not before the terminal is taken");
        b.enter().unwrap();
        b.pass(&mut win, vec![]).unwrap();
        b.draw().unwrap();
        let vt = bytes.vt(100, 30);
        assert_eq!(vt.row(28).trim(), line, "{}", vt.text());
        assert_eq!(screen::of(&b.ctx), Some(screen));
        let (events, hand_off) = b.take(&plain(KeyCode::Down));
        assert!(!hand_off);
        b.pass(&mut win, events).unwrap();
        b.draw().unwrap();
        let vt = bytes.vt(100, 30);
        assert!(!vt.row(28).contains("screen:"), "put away: {}", vt.text());
        assert_eq!(screen::of(&b.ctx), Some(screen), "still the screen");
        b.leave();
        assert_eq!(screen::of(&b.ctx), None, "a terminal let go has none");
    }
    // A test's backend has none: nothing said, nothing kept.
    let fx = fixture(0);
    let (mut b, _tape, bytes) = backend(&fx, 100, 30, false);
    let mut win = Shared(fx.b.clone());
    b.enter().unwrap();
    b.pass(&mut win, vec![]).unwrap();
    b.draw().unwrap();
    assert!(!bytes.vt(100, 30).text().contains("screen:"));
    assert_eq!(screen::of(&b.ctx), None);
}

/// A line told from outside the passes at start (a refused ssh master, the standard error not
/// held) is not hidden by the screen's: it comes first on the row, the screen's after it.
#[test]
fn x7_screen_a_line_told_at_start_comes_first() {
    let fx = fixture(0);
    let (mut b, tape, bytes) = backend(&fx, 100, 30, false);
    b.screen_in_force = Some(in_force(Remote, From::SshTty));
    tape.0
        .borrow_mut()
        .told
        .push_back("box: the ssh master asked for a password".to_string());
    tape.0.borrow_mut().stop = Some(libc::SIGTERM);
    let mut win = Shared(fx.b.clone());
    let mut no_switch = |_: &mut Backend<Tape, Bytes>| -> io::Result<Option<String>> {
        panic!("no switch in this test")
    };
    assert_eq!(
        b.run(&mut win, &mut no_switch).unwrap(),
        End::Signal(libc::SIGTERM)
    );
    let vt = bytes.last_screen(100, 30);
    assert_eq!(
        vt.row(28).trim(),
        format!("box: the ssh master asked for a password · {SSH_TTY}"),
        "{}",
        vt.text()
    );
}

/// A receipt run (`SOPEN_CELLS`) reads no key, so the start's line would never go: its status row
/// is the window's — the screen is not said there; the help still names it.
#[test]
fn x7_screen_a_receipt_run_does_not_say_it_and_the_help_names_it() {
    let fx = fixture(0);
    let (mut b, _tape, bytes) = backend(&fx, 100, 30, false);
    let tmp = tempfile::tempdir().unwrap();
    b.receipt = Some(Receipt::new(tmp.path().join("cells"), HANG));
    b.screen_in_force = Some(in_force(Remote, From::Variable));
    let mut win = Shared(fx.b.clone());
    b.enter().unwrap();
    b.pass(&mut win, vec![]).unwrap();
    b.draw().unwrap();
    let vt = bytes.vt(100, 30);
    assert!(!vt.text().contains("screen:"), "{}", vt.text());
    crate::gui::help::open(&b.ctx, crate::gui::help::for_window(&[]));
    let page = format!("{:?}", crate::gui::help::carried(&b.ctx));
    assert!(page.contains(VARIABLE_REMOTE), "{page}");
}

/// The in-process switch and back (10 §7.2): the terminal let go has no screen while the window
/// runs; taken again, the screen is the same — not read again, not said again — and the help
/// names it.
#[test]
fn x7_screen_the_switch_and_back_neither_reads_nor_says_it_again() {
    let fx = fixture(0);
    let (mut b, tape, bytes) = backend(&fx, 100, 30, false);
    let screen = in_force(Remote, From::SshConnection);
    b.screen_in_force = Some(screen);
    tape.0.borrow_mut().events.push_back(plain(KeyCode::F(12)));
    tape.0.borrow_mut().stop = Some(libc::SIGTERM);
    let browser = fx.b.clone();
    let ctx = b.ctx.clone();
    let mut switched = 0;
    let mut switch = |b: &mut Backend<Tape, Bytes>| -> io::Result<Option<String>> {
        switched += 1;
        let back = to_window(b, &browser, Ok(Place::Here), no_host, |_window| {
            assert_eq!(screen::of(&ctx), None, "no screen while the window runs");
            Ok(())
        });
        assert_eq!(b.said, None, "not said again");
        assert_eq!(b.screen_in_force, Some(screen), "the same screen");
        assert_eq!(screen::of(&b.ctx), Some(screen), "kept again");
        // The help names it (opened and closed again here: the run's end lets the terminal go).
        crate::gui::help::open(&b.ctx, crate::gui::help::for_window(&[]));
        let page = format!("{:?}", crate::gui::help::carried(&b.ctx));
        assert!(page.contains(SSH_CONNECTION), "{page}");
        crate::gui::help::carry_into(&b.ctx, &Default::default());
        back
    };
    let mut win = Shared(fx.b.clone());
    let end = b.run(&mut win, &mut switch).unwrap();
    assert_eq!(end, End::Signal(libc::SIGTERM));
    assert_eq!(switched, 1);
    assert_eq!(tape.0.borrow().probes, 1, "the terminal asked once");
    let screen_text = bytes.last_screen(100, 30).text();
    assert!(!screen_text.contains("screen:"), "{screen_text}");
}
