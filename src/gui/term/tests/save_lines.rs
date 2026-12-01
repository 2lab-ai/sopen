//! What a viewer says about its Save while the terminal is held (F-backup-stdout): the hex,
//! image and media windows' backup line (`backup of … at …`) and their result line were printed
//! on the standard output — the screen the backend draws — where they stayed among its cells.
//! They go to the standard error, which the terminal holds ([`Stderr`]) and prints once it is
//! let go. A child of its own per case, as
//! [`super::held_stderr_is_kept_bounded_and_written_after`]'s: its fd 1 is the screen and its
//! fd 2 is held, never this test binary's.

use super::*;
use std::path::Path;

/// Set in the children: where each writes what its held standard error kept.
const CHILD: &str = "SOPEN_TEST_TERM_SAVE_LINES_CHILD";
const COLS: u16 = 100;
const ROWS: u16 = 30;

/// The scripted terminal, its standard error held while raw mode is on, as [`Real`]'s is: what
/// the hold kept goes into `kept` when the terminal is let go.
struct Holding {
    tape: Tape,
    stderr: Option<Stderr>,
    kept: Rc<RefCell<Vec<u8>>>,
}

impl Tty for Holding {
    fn raw(&mut self, on: bool) -> io::Result<()> {
        self.tape.raw(on)?;
        if on {
            self.stderr = Some(Stderr::hold()?);
        } else if let Some(held) = self.stderr.take() {
            self.kept.borrow_mut().extend(held.release());
        }
        Ok(())
    }

    fn size(&mut self) -> io::Result<(u16, u16)> {
        self.tape.size()
    }

    fn probe(&mut self) -> Probed {
        self.tape.probe()
    }

    fn drop_input(&mut self) {
        self.tape.drop_input()
    }

    fn next(&mut self, wait: Duration) -> io::Result<Option<CEvent>> {
        self.tape.next(wait)
    }

    fn pending(&mut self) -> io::Result<bool> {
        self.tape.pending()
    }

    fn stopped(&self) -> Option<i32> {
        self.tape.stopped()
    }
}

/// A folder `root` in `tmp` holding one file, `name` with `bytes`: the browser on it, the file's
/// path.
fn browser_with(tmp: &Path, name: &str, bytes: &[u8]) -> (Rc<RefCell<Browser>>, PathBuf) {
    let root = std::fs::canonicalize(tmp).unwrap().join("root");
    std::fs::create_dir(&root).unwrap();
    let file = root.join(name);
    std::fs::write(&file, bytes).unwrap();
    let connect: Connect = Arc::new(|| Ok(Box::new(LocalFs::new()) as Box<dyn RemoteFs + Send>));
    let launch: Launch = Arc::new(|abs: &str, _| Ok(format!("opened {abs}")));
    let browser = Browser::new(Start {
        fs: Box::new(LocalFs::new()),
        connect,
        label: None,
        destination: None,
        abs: root.to_str().unwrap().to_string(),
        cache: tmp.join("cache"),
        state_dir: tmp.join("state"),
        launch,
        git: None,
    });
    (Rc::new(RefCell::new(browser)), file)
}

/// `browser` in the backend, writing this process's standard output, its standard error held:
/// `events` played each once the browser has settled, the last once `landed` says the Save has
/// too; the run ends closed, and what the hold kept is written to `kept_at`.
fn run_held(
    browser: &Rc<RefCell<Browser>>,
    events: Vec<CEvent>,
    landed: impl Fn() -> bool + 'static,
    kept_at: std::ffi::OsString,
) {
    let tape = Tape::default();
    {
        let mut s = tape.0.borrow_mut();
        s.size = (COLS, ROWS);
        s.events.extend(events);
        let (b, script) = (browser.clone(), tape.clone());
        s.gate = Some(Box::new(move || {
            let last = script.0.borrow().events.len() == 1;
            b.borrow().ready() && (!last || landed())
        }));
    }
    let kept = Rc::new(RefCell::new(Vec::new()));
    let holding = Holding {
        tape,
        stderr: None,
        kept: kept.clone(),
    };
    let out = io::BufWriter::with_capacity(1 << 16, io::stdout());
    let mut backend = Backend::new(holding, out, skin(), true);
    let mut win = Shared(browser.clone());
    type Out = io::BufWriter<io::Stdout>;
    let mut no_switch = |_: &mut Backend<Holding, Out>| -> io::Result<Option<String>> {
        panic!("no switch in this test")
    };
    let end = backend.run(&mut win, &mut no_switch).unwrap();
    drop(backend);
    assert_eq!(end, End::Closed);
    std::fs::write(kept_at, &*kept.borrow()).unwrap();
}

/// Not a test of its own (it returns at once): the child of
/// [`a_hex_save_with_the_terminal_held_prints_nothing_on_its_screen`]. The browser on a folder
/// holding one binary file: the file opened (its hex view), Enter (editing), `ab` over its first
/// byte, F5 (Save) — the session's first, so it makes a backup — and Ctrl+Q once it has landed.
#[test]
fn hex_save_child() {
    let Some(kept_at) = std::env::var_os(CHILD) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..=255u8).collect();
    let (browser, file) = browser_with(tmp.path(), "every.bin", &bytes);
    // `..`, then the file.
    let mut events = vec![
        plain(KeyCode::Down),
        plain(KeyCode::Enter),
        plain(KeyCode::Enter),
    ];
    events.extend(typed("ab"));
    events.extend([plain(KeyCode::F(5)), ctrl_q()]);
    let saved = file.clone();
    run_held(
        &browser,
        events,
        move || std::fs::read(&saved).unwrap()[0] == 0xab,
        kept_at,
    );
    assert_eq!(std::fs::read(&file).unwrap()[0], 0xab, "the Save landed");
}

/// Not a test of its own (it returns at once): the child of
/// [`an_image_save_with_the_terminal_held_prints_nothing_on_its_screen`]. The browser on a folder
/// holding one picture, opened and cropped in a window first — the terminal shows a picture in a
/// hand-off box, so a rectangle is drawn on it there, as after F12 — then Ctrl+S (Save, the
/// session's first: it makes a backup) in the terminal, and Ctrl+Q once it has landed.
#[test]
fn image_save_child() {
    let Some(kept_at) = std::env::var_os(CHILD) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut png = Vec::new();
    image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 * 4, y as u8 * 5, 90]))
        .write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let (browser, file) = browser_with(tmp.path(), "photo.png", &png);
    let (w, h) = (f32::from(COLS) * CELL.x, f32::from(ROWS) * CELL.y);
    let mut drv = Driver::new(w, h);
    let mut win = Shared(browser.clone());
    drv.until(&mut win, 20, |w| w.ready());
    drv.key(&mut win, Key::ArrowDown, Modifiers::NONE);
    drv.until(&mut win, 20, |w| w.ready());
    drv.key(&mut win, Key::Enter, Modifiers::NONE);
    drv.until(&mut win, 20, |w| w.ready());
    let c = Pos2::new(w / 2.0, h / 2.0);
    let (from, to) = (c - Vec2::new(60.0, 40.0), c + Vec2::new(60.0, 40.0));
    drv.drag(&mut win, egui::PointerButton::Primary, from, to);
    drv.key(&mut win, Key::C, Modifiers::NONE);
    drv.until(&mut win, 20, |w| w.ready());
    assert!(browser.borrow_mut().would_lose(), "the picture cropped");
    let (saved, before) = (file.clone(), png.clone());
    run_held(
        &browser,
        vec![key(KeyCode::Char('s'), KeyModifiers::CONTROL), ctrl_q()],
        move || std::fs::read(&saved).unwrap() != before,
        kept_at,
    );
    assert_ne!(std::fs::read(&file).unwrap(), png, "the Save landed");
}

/// Not a test of its own (it returns at once): the child of
/// [`a_media_save_with_the_terminal_held_prints_nothing_on_its_screen`]. The browser on a folder
/// holding one mono sound (made by ffmpeg), all in the terminal: the sound opened, M (Mono →
/// Stereo), Ctrl+S (Save, the session's first: it backs the original up) and Ctrl+Q once it has
/// landed.
#[test]
fn media_save_child() {
    let Some(kept_at) = std::env::var_os(CHILD) else {
        return;
    };
    let tools = crate::ffmpeg::resolve().expect("ffmpeg (the parent checked)");
    let tmp = tempfile::tempdir().unwrap();
    let made = tmp.path().join("made.wav");
    let ok = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=1"])
        .arg(&made)
        .status()
        .unwrap()
        .success();
    assert!(ok, "the fixture");
    let wav = std::fs::read(&made).unwrap();
    let (browser, file) = browser_with(tmp.path(), "tone.wav", &wav);
    let mut events = vec![plain(KeyCode::Down), plain(KeyCode::Enter)];
    events.extend(typed("m"));
    events.extend([key(KeyCode::Char('s'), KeyModifiers::CONTROL), ctrl_q()]);
    let (saved, before) = (file.clone(), wav.clone());
    run_held(
        &browser,
        events,
        move || std::fs::read(&saved).unwrap() != before,
        kept_at,
    );
    // Not `assert_ne!`: its message would hold every byte of the sound.
    let now = std::fs::read(&file).unwrap();
    assert!(
        now != wav,
        "the Save landed: {} bytes, as before",
        now.len()
    );
}

/// The `n` characters before each line end in `text`: a line printed onto the screen ends there.
fn printed_lines(text: &str, n: usize) -> Vec<&str> {
    text.match_indices('\n')
        .map(|(end, _)| {
            let start = text[..end]
                .char_indices()
                .rev()
                .nth(n)
                .map_or(0, |(at, _)| at);
            &text[start..end]
        })
        .collect()
}

/// Runs `child` (a test of this module) in a process of its own: nothing but the backend's own
/// bytes reached its screen — no line printed on it, the backup line least of all — and what its
/// held standard error kept has the backup line and the result line of `name`, printed once the
/// terminal was let go. The screen as it was left, as text.
fn nothing_printed_on_the_screen(child: &str, name: &str) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let kept_at = tmp.path().join("kept");
    let test = format!("gui::term::tests::save_lines::{child}");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, &kept_at)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "the child: {out:?}");
    let stdout = String::from_utf8(out.stdout).expect("the child's stdout is UTF-8");
    let from = stdout.find(ENTER).expect("the terminal entered");
    let to = stdout.rfind(LEAVE).expect("the terminal left") + LEAVE.len();
    // Between the two, the standard output is the alternate screen: the backend moves the
    // cursor itself and never sends a line end there, so one is a print onto the screen.
    let held = &stdout[from..to];
    let printed = printed_lines(held, 120);
    assert!(
        !held.contains("backup of"),
        "the backup line on the screen: {printed:#?}"
    );
    assert!(
        printed.is_empty(),
        "lines printed on the screen: {printed:#?}"
    );
    let mut vt = Vt::new(COLS, ROWS);
    vt.feed(held.as_bytes());
    let text = vt.text();
    assert!(!text.contains("backup of"), "{text}");
    let kept = std::fs::read_to_string(&kept_at).unwrap();
    let line = |start: &str, has: &str| {
        kept.lines()
            .any(|l| l.starts_with(start) && l.contains(has))
    };
    assert!(
        line("backup of ", &format!("{name} at ")),
        "the backup line kept:\n{kept}"
    );
    assert!(line("saved ", name), "the result line kept:\n{kept}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("backup of "),
        "and printed once the terminal was let go:\n{err}"
    );
    text
}

/// A hex Save with the terminal held (F-backup-stdout): nothing printed on the screen, and its
/// status row says the Save (the hex view is cells).
#[test]
fn a_hex_save_with_the_terminal_held_prints_nothing_on_its_screen() {
    let text = nothing_printed_on_the_screen("hex_save_child", "every.bin");
    assert!(
        text.contains("saved "),
        "the Save on the status row:\n{text}"
    );
}

/// An image Save with the terminal held (F-backup-stdout): nothing printed on the screen, whose
/// picture is half blocks — its terminal answers nothing of pictures (X7-draw2; a hand-off box
/// before it).
#[test]
fn an_image_save_with_the_terminal_held_prints_nothing_on_its_screen() {
    let text = nothing_printed_on_the_screen("image_save_child", "photo.png");
    assert!(
        text.contains(pictures::blocks::UPPER),
        "the picture in half blocks:\n{text}"
    );
}

/// A media Save with the terminal held (F-backup-stdout): nothing printed on the screen, whose
/// sound is a hand-off box. Needs ffmpeg (skips without it, unless `SOPEN_REQUIRE_FFMPEG` is set).
#[test]
fn a_media_save_with_the_terminal_held_prints_nothing_on_its_screen() {
    match crate::ffmpeg::resolve() {
        Ok(_) => {}
        Err(e) if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
            panic!("SOPEN_REQUIRE_FFMPEG is set but {e}")
        }
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    }
    let text = nothing_printed_on_the_screen("media_save_child", "tone.wav");
    assert!(text.contains(HAND_OFF), "the sound's hand-off box:\n{text}");
}
