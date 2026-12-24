//! The terminal backend (10 §4, X1b): `sopen --tui` runs the file browser in this terminal. Each
//! pass is the window's own — a headless `egui::Context` in the skin, the browser's `ui`, the
//! shell's input hook ([`super::FKeyInput`]) — fed by the translator ([`TermInput`]) from
//! crossterm's events, and what it paints in cells ([`cells`]) is laid onto one grid the size of
//! the terminal ([`compose`]) and printed, only the cells that changed ([`Term`]). So the
//! terminal and the window show the same cells (10 §5, TS-1).
//!
//! - **Entering** (T7, T28): raw mode, the alternate screen, mouse reporting (presses, releases
//!   and drags, SGR-encoded), bracketed paste, focus reports, the cursor hidden; the kitty
//!   keyboard protocol's flag 1 pushed when the terminal answers `CSI ? u`, so Ctrl+digits and
//!   the Ctrl+Shift chords arrive whole, else the legacy encoding and its losses (§9); then the
//!   terminal's unread input is dropped — keys typed while it was away were meant for the window.
//! - **Leaving** (T19): every mode off, the flags popped only if pushed, the cursor shown, the
//!   main screen back, raw mode off — once, whatever ends the run: a close, a panic in a pass
//!   (the message printed after the terminal is back), SIGTERM, SIGHUP or SIGINT (exit 128 + n),
//!   the terminal gone without a word ([`HangUp`]).
//!   A write that fails (a terminal gone with SIGHUP) is ignored there.
//! - **The grid** is the terminal's size in cells, each 8×16 points as in the window; a resize
//!   lays the browser out again at the new size and prints the whole screen.
//! - **Layers** are laid in egui's order — its layer order, then the order of the calls — each
//!   inside its clip, a cell with no RGB background and no glyph leaving what is under it, as the
//!   window paints them. The cursor stands at the caret's cell (a field's: the terminal draws a
//!   Hangul composition there, 10 §4), else it is hidden.
//! - **Hand-off boxes** (T17, 10 §11): cells no layer and no region covers are a pane the window
//!   draws in egui (a viewer not yet in cells; the preview side of a video, a sound or the info
//!   card; the git panel) — in the terminal a frame saying `F12 shows it in the window`; a click
//!   on it is the switch. The text viewer (X3-text), the hex view (X3-hex), the preview side
//!   around them (X3-preview) and the directory tree (X4-tree) are cells, so they are drawn here
//!   as in the window. An image's preview side and its view's frame and rows are cells here only
//!   (TP-kitty), and so is a video's view — its frame, transport and status rows (X7-video): the
//!   window keeps its egui for them (10 §17's TP-kitty and X7-video rows).
//! - **Regions** (10 §4, §8): the cells a screen declared pixels ([`cells::region`]) have a
//!   stand-in here ([`region_stand_in`]), laid at its place in the painting order — a cell layer
//!   above it covers it as it covers cells — and are no hand-off box: a page (`Web`) is §8's
//!   one-row hand-off, `the page is drawn in the window — F12` ([`PAGE_HAND_OFF`]), a picture or a
//!   video a hand-off box titled with its kind. A click where it shows is the switch.
//! - **Pictures** ([`pictures`], 10 §8, TP-kitty, X7-draw2): the start's round trip asks for
//!   kitty's graphics protocol, the cell's size in pixels, XTVERSION and iTerm2's cell size, and
//!   DA1 says whether sixel is drawn; the pick ([`pictures::pick`]) takes kitty's, iTerm2's,
//!   sixel or half blocks from them and the environment, or `SOPEN_PICTURES` / `pictures`. A
//!   picture region that carries its pixels ([`cells::picture`]) and shows in all its cells is
//!   drawn over its stand-in — kitty's in-band, sent once per picture and size, placed again only
//!   when it moves, deleted once a cell layer covers any of its cells (the stand-in shows there
//!   then), freed when it is gone; iTerm2's and sixel written into its cells, which are printed
//!   again as its delete ([`pictures::inline`]) — every picture deleted before a whole reprint and
//!   when the terminal is left, however the run ends. Half blocks are the stand-in itself: the
//!   picture as cells ([`pictures::blocks`]). A click on a picture is the switch, as on its
//!   stand-in (a terminal that answers but does not draw shows the stand-in). F1's help names the
//!   protocol in force and where it came from. A video region that carries its frame
//!   ([`cells::video`], X7-video) is drawn as a picture is, each new frame under a key of its
//!   own; the terminal's context keeps the cell's size ([`pictures::set_cell`]), which a video
//!   decodes at.
//! - **The screen** ([`screen`], 10 §8, T12): this machine's or another's, read once a run at
//!   start; F1's help names it after the pictures, and the terminal's context keeps it while it
//!   is held — for what it changes (a video plays on a local one only, X7-video), whose own
//!   status row says so.
//! - **Colours** are sent as RGB when `COLORTERM` says `truecolor` or `24bit`, else through
//!   [`cells::index256`]; never the 16 indexes a theme repaints (T15).
//! - **Ambiguous width** (10 §10, TS-6): the first time the terminal is taken, `─` is written at
//!   its corner and the cursor report read, with the kitty keyboard query's answer and the
//!   pictures' ([`pictures::answers_of`]), in one round trip ([`probe`]: two seconds' wait at
//!   most). A
//!   terminal that took two cells for it is sent §10's stand-ins for sopen's chrome as each
//!   screen is printed — frames `+ - = |`, the cut `~` ([`narrow`]) — and any other glyph of
//!   ambiguous width (a name's `é`, `♥`) in two cells ([`for_ambiguous_wide`]), so no row is
//!   broken; the grid itself is the window's.
//! - **The receipt** (10 §15): with `SOPEN_CELLS` the grid is written as text once the screen has
//!   settled ([`cells_text`]), and the run ends; a window writes its own the same way
//!   ([`window_receipt`]), so the two are compared by a diff. Both leave the title row blank from
//!   the mode button's place to its end, the clock with it ([`mode_cells`]).
//! - **The clipboard** (§4): egui's `CopyText` is OSC 52; the terminal's paste arrives bracketed.
//! - **The switch** (§7.1–§7.3, T4): F12, Alt+G (the shell's hook, in the terminal only) or a
//!   click on a hand-off box. Where the window would open is read then, as 01 §4a resolves a run;
//!   a HOST is the remote switch ([`remote`]: the window on HOST, the terminal kept and dimmed
//!   until it hands the state back) and no display says how to get one — on the status row,
//!   until the next key. Else the terminal is left, the browser runs in a window of the
//!   terminal's grid size (T16) and comes back with its state when F12 is pressed there or the
//!   window closes (Cmd/Ctrl+Q and +W too); the focused field's edit state goes and comes back
//!   with it. A window that does not open brings the terminal back with the reason (T31).

pub(crate) mod pictures;
mod remote;
pub(crate) mod screen;

use super::browser::{self, Browser};
use super::cells::{self, Buffer, Cells, Kind, Layer, Pen, Position, Region};
use super::chrome::{self, FKey, CELL};
use super::term_input::TermInput;
use super::{Hooks, Outcome, Window};
use anyhow::Result;
use crossterm::event::{Event as CEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use eframe::egui::{self, Pos2, Rect, Vec2};
use ratatui_core::style::Color;
use std::cell::RefCell;
use std::io::{self, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

/// Entering: the alternate screen, mouse reporting (1000 presses and releases, 1002 drags, 1006
/// SGR coordinates), bracketed paste, focus reports, the cursor hidden, the screen cleared.
pub(crate) const ENTER: &str =
    "\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?2004h\x1b[?1004h\x1b[?25l\x1b[2J";
/// The kitty keyboard protocol's flag 1 (DISAMBIGUATE_ESCAPE_CODES), pushed and popped.
pub(crate) const KITTY_PUSH: &str = "\x1b[>1u";
pub(crate) const KITTY_POP: &str = "\x1b[<1u";
/// Leaving: focus reports, bracketed paste and every mouse mode off (1015 and 1003 too, as
/// crossterm turns them off), the colours reset, the cursor shown, the main screen back.
pub(crate) const LEAVE: &str = "\x1b[?1004l\x1b[?2004l\x1b[?1006l\x1b[?1015l\x1b[?1003l\
     \x1b[?1002l\x1b[?1000l\x1b[0m\x1b[?25h\x1b[?1049l";

/// The line printed on the main screen while the browser is in a window (10 §7.2).
pub(crate) const IN_A_WINDOW: &str =
    "xtools is in a window now — close it, or press F12 there, to come back here.";
/// What a hand-off box says (10 §11).
pub(crate) const HAND_OFF: &str = "F12 shows it in the window";
/// What a page's region says in the terminal, on its first row: §8's one-row hand-off.
pub(crate) const PAGE_HAND_OFF: &str = "the page is drawn in the window — F12";
/// The status line while a dialog egui draws (not yet cells) is open.
pub(crate) const MODAL_LINE: &str =
    "a dialog the terminal does not draw yet: F12 shows it in the window, Esc closes it";
/// The status line when there is no display for the window (10 §7.1).
pub const NO_DISPLAY: &str =
    "no display here — sopen config target <host>, or --target, opens the window on another machine";

/// The most text sent to the terminal's clipboard (OSC 52): many terminals refuse or cut more.
pub(crate) const OSC52_MAX: usize = 256 * 1024;

/// The longest a wait for input lasts before a signal is looked for again.
const TICK: Duration = Duration::from_millis(100);
/// The shortest time between two passes no input asked for (an animation asking for every
/// frame): the terminal is not a display with a refresh rate.
const IDLE_FLOOR: Duration = Duration::from_millis(8);

// ---------------------------------------------------------------------------------------------
// The terminal.

/// What the backend asks of its terminal besides the bytes it writes: crossterm's and the
/// system's in a real one ([`Real`]), a script in the tests.
pub(crate) trait Tty {
    /// Raw mode on or off — for the real terminal also the signals that end the run.
    fn raw(&mut self, on: bool) -> io::Result<()>;
    /// The terminal's size in cells.
    fn size(&mut self) -> io::Result<(u16, u16)>;
    /// The window size's four fields — columns, rows, then its width and height in pixels, which
    /// many terminals leave zero — where the system tells them (`TIOCGWINSZ`): the cell's size
    /// when the terminal does not answer `CSI 16 t` ([`pictures::cell_size`]).
    fn pixels(&mut self) -> Option<[u16; 4]> {
        None
    }
    /// Whether the terminal answers `CSI ? u` (the kitty keyboard protocol), draws a glyph of
    /// ambiguous width in two cells (10 §10, TS-6), answers kitty's graphics query `OK` and how
    /// many pixels its cell is (10 §8): asked once, in one round trip, in raw mode on the
    /// alternate screen ([`probe`]).
    fn probe(&mut self) -> Probed;
    /// Drops what the terminal sent that nobody read (10 §4, T28).
    fn drop_input(&mut self);
    /// The next event, waiting at most `wait` for it.
    fn next(&mut self, wait: Duration) -> io::Result<Option<CEvent>>;
    /// Whether an event is waiting.
    fn pending(&mut self) -> io::Result<bool>;
    /// The signal that ends the run, once one came.
    fn stopped(&self) -> Option<i32>;
    /// A line for the status row from outside the passes, once: the real terminal's say that
    /// its standard error is not held, and the refusals of ssh masters that could not ask
    /// ([`crate::remote::take_refusals`]), one line.
    fn told(&mut self) -> Option<String> {
        None
    }
}

/// `told` (a line from outside the passes) before `said`, one line: neither replaces the other,
/// and a line `said` already carries is not said twice.
fn joined(told: Option<String>, said: Option<String>) -> Option<String> {
    match (told, said) {
        (Some(told), Some(said)) if said.contains(told.as_str()) => Some(said),
        (Some(told), Some(said)) => Some(format!("{told} · {said}")),
        (told, said) => told.or(said),
    }
}

/// The terminal sopen runs in: crossterm's raw mode, size and events, each read only once the
/// input is known not to have hung up ([`wait_input`]); the start's probe ([`probe`]: the
/// ambiguous width and the kitty keyboard protocol in one round trip); the system's input queue;
/// SIGTERM, SIGHUP and SIGINT caught around raw mode ([`Signals`]); the standard error held
/// while the terminal is ([`Stderr`]), or a line saying it is not; and from its first hold on, no
/// ssh master sopen starts asks ([`crate::remote::latch_terminal`]).
#[derive(Default)]
struct Real {
    signals: Option<Signals>,
    /// Watches the input while the terminal is held.
    hang_up: Option<HangUp>,
    stderr: Option<Stderr>,
    /// The line [`Tty::told`] gives next.
    told: Option<String>,
    /// That the standard error is not held was said this run.
    unheld_said: bool,
}

/// The standard error `hold` held, or none and — the first time in a run (`said`) — the line
/// saying what that means: what is written to it lands on the screen.
fn held_or_said(hold: io::Result<Stderr>, said: &mut bool) -> (Option<Stderr>, Option<String>) {
    match hold {
        Ok(held) => (Some(held), None),
        Err(e) if !std::mem::replace(said, true) => (
            None,
            Some(format!(
                "the standard error could not be held ({e}): what is written to it lands on \
                 this screen"
            )),
        ),
        Err(_) => (None, None),
    }
}

impl Real {
    /// The input hung up (a terminal closed): the run ends as SIGHUP would end it.
    fn hung_up(e: io::Error) -> io::Error {
        if e.kind() == io::ErrorKind::BrokenPipe {
            stop(libc::SIGHUP);
        }
        e
    }

    /// Whether an event can be read without waiting: crossterm's own queue (it may hold events
    /// parsed from one read), else input waiting — never asked of crossterm on a hung-up input.
    fn ready(&mut self) -> io::Result<bool> {
        wait_input(libc::STDIN_FILENO, Duration::ZERO).map_err(Self::hung_up)?;
        #[cfg(debug_assertions)]
        held_before_poll();
        crossterm::event::poll(Duration::ZERO)
    }
}

/// `SOPEN_TEST_HOLD_POLL=<file>`, read by a debug build only (the tests'): while `<file>` is there
/// the loop waits here, between the look at the input and crossterm's read of it, and says so
/// with `<file>.held`.
#[cfg(debug_assertions)]
fn held_before_poll() {
    let Some(file) = std::env::var_os("SOPEN_TEST_HOLD_POLL").map(PathBuf::from) else {
        return;
    };
    if file.exists() {
        let _ = std::fs::write(file.with_extension("held"), "");
    }
    while file.exists() {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The terminal's input watched for its hang-up, on a thread of its own, while the loop reads it.
/// [`wait_input`] looks before each of crossterm's reads, but a terminal that goes between the two
/// leaves crossterm reading a hung-up input's empty reads for ever, never back to look at the time
/// or a signal (crossterm 0.29's `mio` source): sopen ran on for hours at a core's full speed, and
/// only SIGKILL ended it. The run is told to end as SIGHUP would end it, and the input becomes one
/// that is silent, whose read gives crossterm back — so the run ends as any does, and what it
/// waits for then (a journal, a Save's outcome) is waited for.
struct HangUp(Arc<AtomicBool>);

/// How often [`HangUp`]'s thread looks whether the terminal is still held.
const HUNG_UP_LOOK: Duration = Duration::from_millis(500);

impl HangUp {
    fn watch(input: libc::c_int) -> io::Result<HangUp> {
        use std::os::fd::AsRawFd as _;
        // Its other end is never written to nor closed, so a read of it would block.
        let (silent, open) = std::os::unix::net::UnixStream::pair()?;
        silent.set_nonblocking(true)?;
        let let_go = Arc::new(AtomicBool::new(false));
        let over = let_go.clone();
        std::thread::Builder::new()
            .name("sopen-tty".into())
            .spawn(move || {
                while !over.load(Ordering::SeqCst) {
                    match wait_input(input, HUNG_UP_LOOK) {
                        Ok(Input::Quiet) => {}
                        // The loop's to read.
                        Ok(Input::Ready) => std::thread::sleep(TICK),
                        // The terminal was let go meanwhile: a window has the run now.
                        Err(_) if over.load(Ordering::SeqCst) => return,
                        Err(_) => {
                            stop(libc::SIGHUP);
                            // SAFETY: a silent, open socket over the input this run has held.
                            unsafe { libc::dup2(silent.as_raw_fd(), input) };
                            std::mem::forget(open);
                            return;
                        }
                    }
                }
            })?;
        Ok(HangUp(let_go))
    }
}

impl Drop for HangUp {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Tty for Real {
    /// The signal handlers enclose raw mode: on before it, off after it — so a signal never finds
    /// raw mode on without them — and off again when raw mode does not come on.
    fn raw(&mut self, on: bool) -> io::Result<()> {
        if on {
            self.signals = Some(Signals::watch());
            // From before raw mode, held standard error or not (ssh asks on `/dev/tty`), and for
            // good: no ssh master sopen starts asks again.
            crate::remote::latch_terminal();
            if let Err(e) = crossterm::terminal::enable_raw_mode() {
                self.signals = None;
                return Err(e);
            }
            self.hang_up = HangUp::watch(libc::STDIN_FILENO).ok();
            let (held, said) = held_or_said(Stderr::hold(), &mut self.unheld_said);
            self.stderr = held;
            self.told = self.told.take().or(said);
        } else {
            // Raw mode off first: what was kept prints with its line ends as written.
            let off = crossterm::terminal::disable_raw_mode();
            self.hang_up = None;
            if let Some(held) = self.stderr.take() {
                held.release();
            }
            self.signals = None;
            off?;
        }
        Ok(())
    }

    fn size(&mut self) -> io::Result<(u16, u16)> {
        crossterm::terminal::size()
    }

    fn pixels(&mut self) -> Option<[u16; 4]> {
        // SAFETY: a zeroed winsize, filled in by the ioctl on the standard output, a terminal.
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        // SAFETY: TIOCGWINSZ writes one winsize into the live one given.
        let got = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) };
        (got == 0).then_some([size.ws_col, size.ws_row, size.ws_xpixel, size.ws_ypixel])
    }

    fn probe(&mut self) -> Probed {
        let probed = probe(libc::STDOUT_FILENO, libc::STDIN_FILENO, PROBE_WAIT);
        probed.map_err(Self::hung_up).unwrap_or_default()
    }

    fn drop_input(&mut self) {
        // SAFETY: a plain call on the standard input, a terminal (`--tui` asks for one).
        unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) };
        // And what crossterm already read: bounded, as a key held down keeps sending.
        for _ in 0..4096 {
            match self.ready() {
                Ok(true) if crossterm::event::read().is_ok() => {}
                _ => break,
            }
        }
    }

    fn next(&mut self, wait: Duration) -> io::Result<Option<CEvent>> {
        if self.ready()? {
            return crossterm::event::read().map(Some);
        }
        // Input, a hang-up or a signal (a resize: crossterm's SIGWINCH) ends the wait.
        match wait_input(libc::STDIN_FILENO, wait).map_err(Self::hung_up)? {
            Input::Ready if self.ready()? => crossterm::event::read().map(Some),
            _ => Ok(None),
        }
    }

    fn pending(&mut self) -> io::Result<bool> {
        self.ready()
    }

    fn stopped(&self) -> Option<i32> {
        let signal = STOP.load(Ordering::SeqCst);
        (signal != 0).then_some(signal)
    }

    fn told(&mut self) -> Option<String> {
        let refusals = crate::remote::take_refusals().into_iter().map(Some);
        refusals.fold(self.told.take(), joined)
    }
}

/// What the terminal's input says ([`wait_input`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    /// Something to read.
    Ready,
    /// Nothing within the wait (or a signal ended it).
    Quiet,
}

/// Waits at most `wait` for input on `fd`, a terminal: a hang-up, an error on it or a closed fd
/// is an error (`BrokenPipe`) at once — crossterm's reader would read its empty reads in a loop
/// for ever, never back to look at the time or a signal (crossterm 0.29's `mio` source).
pub(crate) fn wait_input(fd: libc::c_int, wait: Duration) -> io::Result<Input> {
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = libc::c_int::try_from(wait.as_millis()).unwrap_or(libc::c_int::MAX);
    // SAFETY: one live pollfd.
    let n = unsafe { libc::poll(&mut poll, 1, ms) };
    if n < 0 {
        let e = io::Error::last_os_error();
        return match e.kind() {
            io::ErrorKind::Interrupted => Ok(Input::Quiet),
            _ => Err(e),
        };
    }
    if poll.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
        return Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the terminal hung up",
        ));
    }
    Ok(if poll.revents & libc::POLLIN != 0 {
        Input::Ready
    } else {
        Input::Quiet
    })
}

/// The start's one round trip (10 §4, §8, §10, TS-6): `─` at the screen's corner, then the cursor
/// position report asked for (DSR 6), the kitty keyboard protocol's flags (`CSI ? u`), kitty's
/// graphics query ([`pictures::QUERY`]), the cell's size in pixels (`CSI 16 t`), the terminal's
/// name and version (XTVERSION, `CSI > q`), iTerm2's cell size (`OSC 1337 ; ReportCellSize ST`)
/// and the device attributes (DA1, whose `4` is sixel) — answered in that order, so the
/// attributes say that the answers are all in. A terminal that knows none of the middle ones
/// ignores them (an APC string, a window op, an OSC); what one that cannot parse them prints is
/// on the alternate screen, which the first print clears.
pub(crate) const PROBE: &str = concat!(
    "\x1b[1;1H─\x1b[6n\x1b[?u",
    pictures::query!(),
    "\x1b[16t\x1b[>q\x1b]1337;ReportCellSize\x1b\\\x1b[c"
);

/// The longest the probe waits for the terminal's answers (crossterm's own kitty query waited as
/// long).
const PROBE_WAIT: Duration = Duration::from_secs(2);

/// What the terminal answered at start ([`probe`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Probed {
    /// It answers `CSI ? u`: the kitty keyboard protocol's flag 1 is pushed.
    pub kitty: bool,
    /// It drew `─` in two cells: an ambiguous-wide terminal (10 §10).
    pub ambiguous: bool,
    /// What it answered of pictures (10 §8: kitty's `OK`, DA1's `4`, XTVERSION, `ReportCellSize`,
    /// the cell's size; the pick is [`pictures::pick`]'s).
    pub pictures: pictures::Answers,
}

/// What the terminal behind `out` and `input` (in raw mode) is ([`Probed`]): [`PROBE`] written,
/// then its answers read up to the device attributes' — the last cursor report before them (a key
/// typed ahead can read as one: Shift+F3 is `CSI 1;2R`), whose column is 3 after a glyph that took
/// two cells from the first, whether the kitty flags came, and what it said of pictures
/// ([`pictures::answers_of`]). No answer, or nothing within `wait`: one cell, no kitty protocol,
/// nothing of pictures — the probe never holds the start for longer. A key
/// typed meanwhile is read with the answers and goes with them: input before the first screen is
/// dropped (T28). A hung-up input is an error (`BrokenPipe`), as [`wait_input`]'s.
pub(crate) fn probe(out: libc::c_int, input: libc::c_int, wait: Duration) -> io::Result<Probed> {
    let mut bytes = PROBE.as_bytes();
    while !bytes.is_empty() {
        // SAFETY: a write of a live buffer to an fd the caller owns.
        let n = unsafe { libc::write(out, bytes.as_ptr().cast(), bytes.len()) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        bytes = &bytes[n as usize..];
    }
    let deadline = Instant::now() + wait;
    let mut got = Vec::new();
    loop {
        let answered = answers(&got);
        let left = deadline.saturating_duration_since(Instant::now());
        if answered.all_in || left.is_zero() {
            return Ok(Probed {
                kitty: answered.kitty,
                ambiguous: answered.report.is_some_and(|(_, column)| column >= 3),
                pictures: answered.pictures,
            });
        }
        if wait_input(input, left)? == Input::Quiet {
            continue;
        }
        let mut chunk = [0u8; 256];
        // SAFETY: a read into a live buffer from an fd the caller owns, which has input.
        let n = unsafe { libc::read(input, chunk.as_mut_ptr().cast(), chunk.len()) };
        match n {
            0 => {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "the terminal hung up",
                ))
            }
            n if n < 0 => {
                let e = io::Error::last_os_error();
                if e.kind() != io::ErrorKind::Interrupted {
                    return Err(e);
                }
            }
            n => got.extend_from_slice(&chunk[..n as usize]),
        }
    }
}

/// What the terminal's answers to [`PROBE`] say so far ([`answers`]).
#[derive(Debug, Default)]
struct Answered {
    /// The last cursor report (`CSI row ; column R`).
    report: Option<(u16, u16)>,
    /// The kitty flags came (`CSI ? flags u`).
    kitty: bool,
    /// What they say of pictures ([`pictures::answers_of`]).
    pictures: pictures::Answers,
    /// The device attributes (`CSI ? … c`), the last answer asked for, came.
    all_in: bool,
}

/// What the answers in `got` (keys typed meanwhile among them) say: all of them, those read with
/// the device attributes too (a terminal may send them first) — the attributes end the wait, not
/// the reading.
fn answers(got: &[u8]) -> Answered {
    let mut out = Answered {
        pictures: pictures::answers_of(got),
        ..Answered::default()
    };
    for (body, last) in pictures::csis(got) {
        match last {
            b'R' => {
                let read = body
                    .split_once(';')
                    .and_then(|(row, column)| Some((row.parse().ok()?, column.parse().ok()?)));
                out.report = read.or(out.report);
            }
            b'u' if body.starts_with('?') => out.kitty = true,
            b'c' if body.starts_with('?') => out.all_in = true,
            _ => {}
        }
    }
    out
}

/// Where `needle` first stands in `hay`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The most of the standard error kept while the terminal is held ([`Stderr`]): the last bytes.
pub(crate) const STDERR_KEPT: usize = 1024 * 1024;

/// The standard error held while the terminal is (10 §4): what is written to it — a worker's
/// line, a panic on another thread, a child's message — would land on the screen sopen draws and
/// stay there; it goes to a pipe instead, its last [`STDERR_KEPT`] bytes are kept, and they are
/// written to the real standard error when the terminal is let go (after the alternate screen
/// is left), after a line saying how many went before them. A child started meanwhile keeps the
/// pipe as its standard error: what it writes later goes straight to the real one.
pub(crate) struct Stderr {
    /// The real standard error, put back on release.
    saved: libc::c_int,
    held: Arc<Mutex<Held>>,
    /// The reader read the pipe's end.
    done: std::sync::mpsc::Receiver<()>,
}

/// What the reader of a held standard error has: the last bytes, how many went before them, and
/// whether the hold is over (then it passes bytes on).
#[derive(Default)]
struct Held {
    kept: std::collections::VecDeque<u8>,
    dropped: usize,
    released: bool,
}

impl Stderr {
    /// Fd 2 becomes a pipe's end; a thread reads the other.
    pub fn hold() -> io::Result<Stderr> {
        let mut ends = [-1; 2];
        // SAFETY: two out-ints for the pipe; dup, dup2, fcntl and close on fds this process
        // owns.
        let (read, saved) = unsafe {
            if libc::pipe(ends.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let saved = libc::dup(2);
            if saved < 0 || libc::dup2(ends[1], 2) < 0 {
                let e = io::Error::last_os_error();
                for fd in [ends[0], ends[1], saved] {
                    if fd >= 0 {
                        libc::close(fd);
                    }
                }
                return Err(e);
            }
            libc::close(ends[1]);
            // Children inherit fd 2 (the pipe), never these two.
            for fd in [ends[0], saved] {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            (ends[0], saved)
        };
        // SAFETY: the read end is this process's, owned by the File from here on.
        let mut from = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(read) };
        let held: Arc<Mutex<Held>> = Arc::default();
        let into = held.clone();
        let (end, done) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("sopen-stderr".into())
            .spawn(move || {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = std::io::Read::read(&mut from, &mut chunk) {
                    if n == 0 {
                        break;
                    }
                    let mut held = into.lock().unwrap_or_else(|p| p.into_inner());
                    if held.released {
                        let _ = io::stderr().write_all(&chunk[..n]);
                        continue;
                    }
                    held.kept.extend(&chunk[..n]);
                    let over = held.kept.len().saturating_sub(STDERR_KEPT);
                    held.kept.drain(..over);
                    held.dropped += over;
                }
                let _ = end.send(());
            });
        if let Err(e) = spawned {
            // SAFETY: puts the real standard error back and closes the copy.
            unsafe {
                libc::dup2(saved, 2);
                libc::close(saved);
            }
            return Err(e);
        }
        Ok(Stderr { saved, held, done })
    }

    /// Fd 2 is the real standard error again and what was kept is written there (after how much
    /// went before it); what comes later through the pipe is passed straight on, after it. What
    /// was kept.
    pub fn release(self) -> Vec<u8> {
        // SAFETY: dup2 and close of fds this process owns.
        unsafe {
            libc::dup2(self.saved, 2);
            libc::close(self.saved);
        }
        // The pipe's last write end is closed now — unless a child started meanwhile holds one:
        // its end is not waited for long.
        let _ = self.done.recv_timeout(Duration::from_millis(200));
        let mut held = self.held.lock().unwrap_or_else(|p| p.into_inner());
        held.released = true;
        let kept: Vec<u8> = std::mem::take(&mut held.kept).into();
        let mut err = io::stderr();
        if held.dropped > 0 {
            let _ = writeln!(err, "… {} bytes of stderr dropped", held.dropped);
        }
        // Under the lock: the reader passes later bytes on only after these.
        let _ = err.write_all(&kept);
        kept
    }
}

/// The signal that ended the run (0: none yet).
static STOP: AtomicI32 = AtomicI32::new(0);

const STOPS: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGHUP, libc::SIGINT];

/// The handler: one atomic store, async-signal-safe.
extern "C" fn stop(signal: libc::c_int) {
    let _ = STOP.compare_exchange(0, signal, Ordering::SeqCst, Ordering::SeqCst);
}

/// SIGTERM, SIGHUP and SIGINT end the run while the terminal is held — the loop sees it within
/// [`TICK`] and leaves the terminal as it found it (T19) — and are put back as they were when it
/// is let go (a switched window ends by them as any window does). A signal that was ignored
/// stays ignored.
struct Signals {
    before: [Option<libc::sigaction>; 3],
}

impl Signals {
    fn watch() -> Signals {
        let mut before = [None; 3];
        for (signal, before) in STOPS.into_iter().zip(&mut before) {
            // SAFETY: whole `sigaction`s; the handler only stores into an atomic.
            unsafe {
                let mut old: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, std::ptr::null(), &mut old) != 0
                    || old.sa_sigaction == libc::SIG_IGN
                {
                    continue;
                }
                let mut new: libc::sigaction = std::mem::zeroed();
                new.sa_sigaction = stop as extern "C" fn(libc::c_int) as libc::sighandler_t;
                libc::sigemptyset(&mut new.sa_mask);
                new.sa_flags = libc::SA_RESTART;
                if libc::sigaction(signal, &new, std::ptr::null_mut()) == 0 {
                    *before = Some(old);
                }
            }
        }
        Signals { before }
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for (signal, before) in STOPS.into_iter().zip(&self.before) {
            if let Some(before) = before {
                // SAFETY: the disposition found when the watch started.
                unsafe { libc::sigaction(signal, before, std::ptr::null_mut()) };
            }
        }
    }
}

/// A run of the terminal ended by a signal (exit 128 + the signal, as a shell reports it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signalled(pub i32);

impl Signalled {
    pub fn exit_code(&self) -> u8 {
        128u8.saturating_add(u8::try_from(self.0).unwrap_or(0))
    }
}

impl std::fmt::Display for Signalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            libc::SIGHUP => f.write_str("the terminal hung up"),
            libc::SIGINT => f.write_str("interrupted (SIGINT)"),
            libc::SIGTERM => f.write_str("terminated (SIGTERM)"),
            n => write!(f, "ended by signal {n}"),
        }
    }
}

impl std::error::Error for Signalled {}

/// Whether `COLORTERM` (its value) says the terminal takes RGB colours (10 §4).
pub(crate) fn truecolor(colorterm: Option<&str>) -> bool {
    matches!(colorterm, Some("truecolor" | "24bit"))
}

// ---------------------------------------------------------------------------------------------
// The screen.

/// What the terminal shows: the grid as the layers lay it, the cursor's cell, the hand-off boxes
/// and the cells the regions' stand-ins show in ([`region_stand_in`]) — a click on any of them is
/// the switch — and the picture regions that carry their pixels, each whole or not (what a
/// protocol drawing pictures draws over its stand-in: [`pictures::Drawer`]).
#[derive(Debug, Clone)]
pub(crate) struct Screen {
    pub buf: Buffer,
    pub caret: Option<Position>,
    pub hand_offs: Vec<Cells>,
    pub regions: Vec<Cells>,
    pub pictures: Vec<pictures::Shown>,
}

impl Screen {
    /// Every picture over cells `r` (a box laid after the layers: an egui dialog's, a line on the
    /// status row) is no longer whole.
    fn covered(&mut self, r: Cells) {
        for p in self.pictures.iter_mut().filter(|p| p.at.intersects(r)) {
            p.whole = false;
        }
    }
}

/// The cell under `p` (points) on a grid whose cell (0, 0) is at the screen's corner.
fn cell_at(p: Pos2) -> (i32, i32) {
    ((p.x / CELL.x).round() as i32, (p.y / CELL.y).round() as i32)
}

/// The screen of the pass just run in `ctx` on a `cols` × `rows` grid, as the terminal shows it
/// and the window's receipt lays its own ([`window_receipt`]): its `layers` and its regions'
/// stand-ins laid out ([`compose`]); where nothing is, a hand-off box titled with the text egui
/// drew in its top line (`titles`: a pane's frame title); a dialog egui draws (not yet in cells)
/// a hand-off box where it stands — its keys still go to it, Esc closing it as in the window —
/// under what is in cells above it in egui's painting order; `said` (the backend's line), or that
/// dialog's, on the status row.
fn screen_of(
    ctx: &egui::Context,
    layers: &[Arc<Layer>],
    titles: &[(Pos2, String)],
    cols: u16,
    rows: u16,
    said: Option<&str>,
) -> Screen {
    let mut screen = compose(ctx, layers, cols, rows);
    let wide = cells::ambiguous_wide(ctx);
    let modal = ctx.memory(|m| m.top_modal_layer());
    let egui_only = modal.filter(|m| !layers.iter().any(|l| l.layer == *m));
    let stands = egui_only.and_then(|m| ctx.memory(|mem| mem.area_rect(m.id)));
    for &r in &screen.hand_offs {
        hand_off(&mut screen.buf, r, title_at(titles, r), wide);
    }
    if let Some(r) = stands.and_then(|rect| cells_over(rect, cols, rows)) {
        hand_off(&mut screen.buf, r, title_at(titles, r), wide);
        screen.hand_offs.push(r);
        screen.covered(r);
        screen.caret = screen.caret.filter(|c| !r.contains(*c));
        // What is in cells above the dialog in egui's painting order — the key help, a later
        // area of its own order — stays over its box.
        let place = area_place(ctx);
        let above = egui_only.map(&place);
        let mut covered = vec![false; usize::from(cols) * usize::from(rows)];
        for l in painting_order(ctx, layers) {
            if Some(place(l.layer)) > above {
                lay_layer(&mut screen.buf, &mut covered, l, cols, rows);
            }
        }
    }
    if let Some(line) = said.or(stands.map(|_| MODAL_LINE)) {
        say(&mut screen.buf, line, wide);
        screen.covered(Cells::new(0, rows.saturating_sub(2), cols, 1));
    }
    screen
}

/// The grid of `cols` × `rows` as `layers` (one pass's, [`cells::layers`]) lay it with the
/// pass's regions ([`cells::regions`]): the skin's body under everything; then each layer, and
/// each region's stand-in ([`region_stand_in`]) as a layer of its own, in egui's painting order
/// — its layer order (the areas' order of `ctx`, back to front), then the order of the calls —
/// each cell whose centre is inside the layer's clip. A cell with no RGB background and a blank
/// keeps what is under it (the window paints nothing there); no RGB foreground is the skin's text
/// colour. A wide glyph takes its second cell too, and a glyph written over half of one erases
/// the rest of it, as a terminal does. A layer above a region covers its stand-in as it covers
/// cells; the cells the stand-in still shows in are the screen's `regions`, and a picture region
/// that carries its pixels is one of the screen's `pictures`, whole when its stand-in shows in
/// every one of its cells (none covered, none outside its clip or the screen). Cells nothing
/// covers are hand-off boxes.
pub(crate) fn compose(ctx: &egui::Context, layers: &[Arc<Layer>], cols: u16, rows: u16) -> Screen {
    let p = chrome::PALETTE;
    let all = Cells::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(all);
    cells::fill(&mut buf, all, Pen::new(p.text, p.back));
    let wide = cells::ambiguous_wide(ctx);
    let blocks = pictures::blocks::of(ctx);
    let n = usize::from(cols) * usize::from(rows);
    let mut covered = vec![false; n];
    let mut caret = None;
    let regions = cells::regions(ctx);
    // Per region laid so far, the cells its stand-in still shows in, and the region; what a later
    // layer laid.
    let mut shows: Vec<Vec<bool>> = vec![];
    let mut laid_regions: Vec<&Region> = vec![];
    let mut laid = vec![false; n];
    for item in painting_order_of(ctx, layers, &regions) {
        match item {
            Laid::Layer(l) if shows.is_empty() => {
                if let Some(at) = lay_layer(&mut buf, &mut covered, l, cols, rows) {
                    caret = Some(at);
                }
            }
            Laid::Layer(l) => {
                laid.fill(false);
                if let Some(at) = lay_layer(&mut buf, &mut laid, l, cols, rows) {
                    caret = Some(at);
                }
                for (at, _) in laid.iter().enumerate().filter(|&(_, &took)| took) {
                    covered[at] = true;
                    shows.iter_mut().for_each(|s| s[at] = false);
                }
            }
            Laid::Region(r) => {
                let mut mine = vec![false; n];
                let stand_in = match (blocks, &r.picture) {
                    (Some(cell), Some(picture)) => half_blocks(ctx, r, picture, cell, wide),
                    _ => region_stand_in(r, wide),
                };
                lay_layer(&mut buf, &mut mine, &stand_in, cols, rows);
                for (cell, &took) in covered.iter_mut().zip(&mine) {
                    *cell |= took;
                }
                shows.push(mine);
                laid_regions.push(r);
            }
        }
    }
    let hand_offs = uncovered(&covered, cols, rows);
    for &r in &hand_offs {
        hand_off(&mut buf, r, "", wide);
    }
    // A picture region's cells on screen, all of which its stand-in must still show in.
    let pictures = (laid_regions.iter().zip(&shows))
        .filter_map(|(r, s)| {
            let picture = r.picture.clone()?;
            let (ox, oy) = cell_at(r.origin);
            let (x, y) = (ox + i32::from(r.cells.x), oy + i32::from(r.cells.y));
            let on = |v: i32, n: u16| u16::try_from(v).ok().filter(|&v| v < n);
            let at = match (on(x, cols), on(y, rows)) {
                (Some(x), Some(y)) => Cells::new(x, y, r.cells.width, r.cells.height),
                _ => Cells::default(),
            };
            let inside = at.right() <= cols && at.bottom() <= rows && !at.is_empty();
            let whole = inside
                && (at.top()..at.bottom()).all(|y| {
                    (at.left()..at.right())
                        .all(|x| s[usize::from(y) * usize::from(cols) + usize::from(x)])
                });
            let kind = r.kind;
            Some(pictures::Shown {
                picture,
                at,
                whole,
                kind,
            })
        })
        .collect();
    // As rectangles, from a mask of the cells each does not show in.
    let regions = (shows.iter())
        .flat_map(|s| uncovered(&s.iter().map(|&m| !m).collect::<Vec<_>>(), cols, rows))
        .collect();
    Screen {
        buf,
        caret,
        hand_offs,
        regions,
        pictures,
    }
}

/// `layers` in egui's painting order: its layer order (the areas' order of `ctx`, back to
/// front), then the order of the calls.
fn painting_order<'a>(ctx: &egui::Context, layers: &'a [Arc<Layer>]) -> Vec<&'a Arc<Layer>> {
    let place = area_place(ctx);
    let mut sorted: Vec<(usize, &Arc<Layer>)> = layers.iter().enumerate().collect();
    sorted.sort_by_key(|&(call, l)| (place(l.layer), call));
    sorted.into_iter().map(|(_, l)| l).collect()
}

/// A layer of the pass, or one of its regions, in egui's painting order ([`painting_order_of`]).
enum Laid<'a> {
    Layer(&'a Arc<Layer>),
    Region(&'a Region),
}

/// `layers` and `regions` in egui's painting order, as [`painting_order`]: a region declared
/// after the first `after` layers of the pass ([`Region::after`]) goes after them and before the
/// next, regions declared together in the order they were.
fn painting_order_of<'a>(
    ctx: &egui::Context,
    layers: &'a [Arc<Layer>],
    regions: &'a [Arc<Region>],
) -> Vec<Laid<'a>> {
    let place = area_place(ctx);
    let mut sorted: Vec<((egui::Order, usize), usize, Laid<'a>)> = (layers.iter().enumerate())
        .map(|(call, l)| (place(l.layer), 2 * call + 1, Laid::Layer(l)))
        .collect();
    sorted
        .extend((regions.iter()).map(|r| (place(r.layer), 2 * r.after, Laid::Region(r.as_ref()))));
    // Stable: regions with one place keep the order they were declared in.
    sorted.sort_by_key(|&(place, call, _)| (place, call));
    sorted.into_iter().map(|(_, _, laid)| laid).collect()
}

/// Where egui paints a layer: its order, then its area's place in the areas of `ctx` (back to
/// front; one egui does not list goes last in its order).
fn area_place(ctx: &egui::Context) -> impl Fn(egui::LayerId) -> (egui::Order, usize) {
    let order: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
    move |layer| {
        let area = order.iter().position(|o| *o == layer);
        (layer.order, area.unwrap_or(usize::MAX))
    }
}

/// Lays layer `l` onto `buf` (`cols` × `rows`, see [`compose`]): each cell whose centre is
/// inside its clip, the cells it took marked in `covered`; its caret's cell on screen.
fn lay_layer(
    buf: &mut Buffer,
    covered: &mut [bool],
    l: &Layer,
    cols: u16,
    rows: u16,
) -> Option<Position> {
    let screen = Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(f32::from(cols) * CELL.x, f32::from(rows) * CELL.y),
    );
    let visible = l.clip.intersect(screen);
    let (ox, oy) = cell_at(l.origin);
    let on_screen = |x: u16, y: u16| {
        let (sx, sy) = (ox + i32::from(x), oy + i32::from(y));
        let inside = (0..i32::from(cols)).contains(&sx) && (0..i32::from(rows)).contains(&sy);
        let seen = visible.contains(l.rect(Cells::new(x, y, 1, 1)).center());
        (inside && seen).then_some((sx as u16, sy as u16))
    };
    let a = l.buf.area;
    for y in a.top()..a.bottom() {
        let mut x = a.left();
        while x < a.right() {
            let cell = &l.buf[(x, y)];
            let width = (cells::width(cell.symbol()) as u16).clamp(1, 2);
            let width = width.min(a.right() - x);
            // A wide glyph with one of its cells outside the clip is a blank in the cell
            // inside it (the window shows half a glyph there; a terminal cannot), never
            // written past the clip.
            let first = on_screen(x, y);
            let second = (width == 2).then(|| on_screen(x + 1, y));
            let (at, cell, width) = match (first, second) {
                (Some(at), None | Some(Some(_))) => (Some(at), cell.clone(), width),
                (Some(at), Some(None)) => (Some(at), blank_of(cell), 1),
                (None, Some(Some(at))) => (Some(at), blank_of(cell), 1),
                (None, _) => (None, cell.clone(), width),
            };
            if let Some((sx, sy)) = at {
                if lay(buf, sx, sy, &cell, width) {
                    for k in 0..width.min(cols - sx) {
                        covered[usize::from(sy) * usize::from(cols) + usize::from(sx + k)] = true;
                    }
                }
            }
            x += (cells::width(l.buf[(x, y)].symbol()) as u16)
                .clamp(1, 2)
                .min(a.right() - x);
        }
    }
    l.caret
        .and_then(|c| on_screen(c.x, c.y))
        .map(|(x, y)| Position::new(x, y))
}

/// Lays `cell` of a layer, `width` cells wide, at (`x`, `y`) of `buf`; false when it leaves
/// what is under it (no background, no glyph).
fn lay(buf: &mut Buffer, x: u16, y: u16, cell: &ratatui_core::buffer::Cell, width: u16) -> bool {
    let symbol = cell.symbol();
    let blank = symbol.trim().is_empty();
    let bg = match cell.bg {
        Color::Rgb(..) => cell.bg,
        _ if blank => return false,
        _ => buf[(x, y)].bg,
    };
    let fg = match cell.fg {
        Color::Rgb(..) => cell.fg,
        _ => rgb(chrome::PALETTE.text),
    };
    // The cells it takes here; a glyph cut by the screen's edge, a control character (it would
    // move the terminal's cursor) and a wide blank are blanks.
    let span = width.min(buf.area.right() - x);
    let printable = !symbol.chars().any(char::is_control);
    // A cell with no symbol stays so: the mark of a letter its screen laid in two ([`glyphs`]),
    // put by `cells::put_laid` alone. A later write over the letter alone leaves the mark, which
    // the printer reads as a blank in its pen.
    let shown = if symbol.is_empty() {
        ""
    } else if printable && !blank && cells::width(symbol) == usize::from(span) {
        symbol
    } else {
        " "
    };
    // Half of a wide glyph to the left written over: the rest of it goes.
    if x > buf.area.left() && cells::width(buf[(x - 1, y)].symbol()) > 1 {
        buf[(x - 1, y)].set_symbol(" ");
    }
    for k in 0..span {
        let c = &mut buf[(x + k, y)];
        c.set_symbol(if k == 0 { shown } else { " " });
        c.fg = fg;
        c.bg = bg;
        c.modifier = ratatui_core::style::Modifier::empty();
    }
    true
}

/// `cell` with a blank in place of its glyph (its colours kept).
fn blank_of(cell: &ratatui_core::buffer::Cell) -> ratatui_core::buffer::Cell {
    let mut blank = cell.clone();
    blank.set_symbol(" ");
    blank
}

fn rgb(c: egui::Color32) -> Color {
    Color::Rgb(c.r(), c.g(), c.b())
}

/// The rectangles of cells no layer covers (`covered`, row by row): from each uncovered cell
/// not taken yet, as far right as the row goes uncovered, then as far down as those cells all
/// do — a pane is a rectangle, so it is found whole.
fn uncovered(covered: &[bool], cols: u16, rows: u16) -> Vec<Cells> {
    let (w, h) = (usize::from(cols), usize::from(rows));
    let mut taken = covered.to_vec();
    let mut out = vec![];
    for y in 0..h {
        for x in 0..w {
            if taken[y * w + x] {
                continue;
            }
            let right = (x..w).take_while(|&k| !taken[y * w + k]).count();
            let down = (y..h)
                .take_while(|&r| (x..x + right).all(|k| !taken[r * w + k]))
                .count();
            for r in y..y + down {
                taken[r * w + x..r * w + x + right].fill(true);
            }
            out.push(Cells::new(x as u16, y as u16, right as u16, down as u16));
        }
    }
    out
}

/// A hand-off box in `r` (10 §11): a single-line frame with `title` (what is there) in its top
/// line, and in its middle [`HAND_OFF`]; laid out after the pass, for the screen's own terminal
/// (`wide`: an ambiguous-wide one, [`cells::frame_in`]).
fn hand_off(buf: &mut Buffer, r: Cells, title: &str, wide: bool) {
    let p = chrome::PALETTE;
    let inner = cells::frame_in(buf, r, title, false, wide);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let shown = cells::fit_start(HAND_OFF, usize::from(inner.width));
    let w = cells::width(&shown) as u16;
    let x = inner.x + (inner.width - w) / 2;
    let y = inner.y + (inner.height - 1) / 2;
    cells::put(buf, x, y, &shown, w.into(), Pen::new(p.text, p.back));
}

/// What region `r` is in the terminal's cells (10 §8, T17) — a picture a protocol draws is laid
/// over it ([`pictures`]), and it shows where none is; where half blocks draw pictures, a picture's
/// region is [`half_blocks`] instead — laid out after the pass for the screen's own
/// terminal (`wide`: an ambiguous-wide one): a layer of its own at the region's cells, origin,
/// egui layer and clip, laid as the pass's layers are ([`compose`]). A page is §8's one-row
/// hand-off — [`PAGE_HAND_OFF`] on its first row from its first cell, cut by the cells that
/// terminal lays it in as the status row's line is ([`say`]), the rest blank; a picture or a
/// video is a hand-off box titled with its kind ([`hand_off`]) — under the picture or the frame
/// a protocol draws over it, where the region carries one.
fn region_stand_in(r: &Region, wide: bool) -> Layer {
    let p = chrome::PALETTE;
    let pen = Pen::new(p.text, p.back);
    let mut buf = Buffer::empty(r.cells);
    match r.kind {
        Kind::Web => {
            cells::fill(&mut buf, r.cells, pen);
            let room = usize::from(r.cells.width);
            let line = cells::shown_in(PAGE_HAND_OFF, wide);
            let shown = cells::fit_start_in(&line, room, wide);
            cells::put_in(&mut buf, r.cells.x, r.cells.y, &shown, room, pen, wide);
        }
        Kind::Picture => hand_off(&mut buf, r.cells, "picture", wide),
        Kind::Video => hand_off(&mut buf, r.cells, "video", wide),
    }
    Layer {
        origin: r.origin,
        layer: r.layer,
        clip: r.clip,
        buf,
        caret: None,
    }
}

/// A picture region's pixels as half blocks (10 §8, [`pictures::blocks`]): its stand-in where
/// half blocks are in force, laid as [`region_stand_in`] is — `▀` a cell, its foreground the upper
/// pixel and its background the lower; in an ambiguous-wide terminal (`wide`) a blank in the mean
/// of the two.
fn half_blocks(
    ctx: &egui::Context,
    r: &Region,
    picture: &cells::Picture,
    cell: (u16, u16),
    wide: bool,
) -> Layer {
    let c = r.cells;
    let colours = pictures::blocks::cached(ctx, picture, (c.width, c.height), cell);
    let mut buf = Buffer::empty(c);
    for (k, &two) in colours.iter().enumerate() {
        let (x, y) = (k % usize::from(c.width), k / usize::from(c.width));
        let cell = &mut buf[(c.x + x as u16, c.y + y as u16)];
        match wide {
            true => {
                cell.set_symbol(" ");
                cell.fg = rgb(two[0]);
                cell.bg = rgb(pictures::blocks::mean(two));
            }
            false => {
                cell.set_symbol(pictures::blocks::UPPER);
                cell.fg = rgb(two[0]);
                cell.bg = rgb(two[1]);
            }
        }
    }
    Layer {
        origin: r.origin,
        layer: r.layer,
        clip: r.clip,
        buf,
        caret: None,
    }
}

/// The texts egui itself drew in `shapes` (a cell's glyph is one grapheme a shape), where they
/// start.
fn titles(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Pos2, String)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(Pos2, String)>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            egui::Shape::Text(t) => {
                let text = t.galley.text().trim();
                if unicode_segmentation::UnicodeSegmentation::graphemes(text, true)
                    .nth(1)
                    .is_some()
                {
                    out.push((t.pos, text.to_string()));
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    for c in shapes {
        walk(&c.shape, &mut out);
    }
    out
}

/// The title of what stands at cells `r`: the first text egui drew in its top line (a pane's
/// frame title, a dialog's), else none.
fn title_at(titles: &[(Pos2, String)], r: Cells) -> &str {
    let top = f32::from(r.y) * CELL.y;
    let (left, right) = (f32::from(r.x) * CELL.x, f32::from(r.right()) * CELL.x);
    (titles.iter())
        .find(|(p, _)| p.y >= top && p.y < top + 1.5 * CELL.y && p.x >= left && p.x < right)
        .map_or("", |(_, t)| t.as_str())
}

/// `line` on the status row — the row above the F-key row — in the error colour, from its
/// second cell, cut with "…" to the row less a cell at either end (as `chrome::status_cells`) —
/// in an ambiguous-wide terminal (`wide`) by the cells it lays the line in, the blanks its letters
/// take in the line's colour: a run of its own, which that terminal's printer cuts nothing of
/// (`cells::put_in`, F-wide-rest).
fn say(buf: &mut Buffer, line: &str, wide: bool) {
    let a = buf.area;
    if a.height < 2 || a.width < 3 {
        return;
    }
    let p = chrome::PALETTE;
    let y = a.bottom() - 2;
    cells::fill(
        buf,
        Cells::new(a.x, y, a.width, 1),
        Pen::new(p.text, p.back),
    );
    let room = usize::from(a.width) - 2;
    let line = cells::shown_in(line, wide);
    let shown = cells::fit_start_in(&line, room, wide);
    cells::put_in(
        buf,
        a.x + 1,
        y,
        &shown,
        room,
        Pen::new(p.error, p.back),
        wide,
    );
}

// ---------------------------------------------------------------------------------------------
// An ambiguous-wide terminal (10 §10, TS-6).

/// The letters of Unicode's East Asian Width A that unicode-width's CJK width keeps one cell wide
/// (0.2.2, against Unicode 17's `EastAsianWidth.txt` through python3's `unicodedata`): Latin-1 and
/// Latin Extended letters, IPA, spacing marks, Greek, Cyrillic, `ⁿ ℓ Ω Å`. 10 §10 counts them
/// ambiguous (python3's `unicodedata`), as TS-6's `é`; a terminal that draws one of them in one
/// cell all the same leaves a blank after it ([`Term::draw`]), never a stale cell.
#[rustfmt::skip]
const A_LETTERS: [(u32, u32); 61] = [
    (0x00A8, 0x00A8), (0x00AA, 0x00AA), (0x00B4, 0x00B4), (0x00B8, 0x00B8), (0x00BA, 0x00BA),
    (0x00C6, 0x00C6), (0x00D0, 0x00D0), (0x00D8, 0x00D8), (0x00DE, 0x00E1), (0x00E6, 0x00E6),
    (0x00E8, 0x00EA), (0x00EC, 0x00ED), (0x00F0, 0x00F0), (0x00F2, 0x00F3), (0x00F8, 0x00FA),
    (0x00FC, 0x00FC), (0x00FE, 0x00FE), (0x0101, 0x0101), (0x0111, 0x0111), (0x0113, 0x0113),
    (0x011B, 0x011B), (0x0126, 0x0127), (0x012B, 0x012B), (0x0131, 0x0133), (0x0138, 0x0138),
    (0x013F, 0x0142), (0x0144, 0x0144), (0x0148, 0x014B), (0x014D, 0x014D), (0x0152, 0x0153),
    (0x0166, 0x0167), (0x016B, 0x016B), (0x01CE, 0x01CE), (0x01D0, 0x01D0), (0x01D2, 0x01D2),
    (0x01D4, 0x01D4), (0x01D6, 0x01D6), (0x01D8, 0x01D8), (0x01DA, 0x01DA), (0x01DC, 0x01DC),
    (0x0251, 0x0251), (0x0261, 0x0261), (0x02C4, 0x02C4), (0x02C7, 0x02C7), (0x02C9, 0x02CB),
    (0x02CD, 0x02CD), (0x02D0, 0x02D0), (0x02D8, 0x02DB), (0x02DD, 0x02DD), (0x02DF, 0x02DF),
    (0x0391, 0x03A1), (0x03A3, 0x03A9), (0x03B1, 0x03C1), (0x03C3, 0x03C9), (0x0401, 0x0401),
    (0x0410, 0x044F), (0x0451, 0x0451), (0x207F, 0x207F), (0x2113, 0x2113), (0x2126, 0x2126),
    (0x212B, 0x212B),
];

/// Whether `c`, one cell wide on the grid, is of ambiguous width (Unicode's East Asian Width A):
/// two cells in an ambiguous-wide terminal.
pub(crate) fn ambiguous(c: char) -> bool {
    UnicodeWidthChar::width(c) == Some(1)
        && (UnicodeWidthChar::width_cjk(c) == Some(2)
            || (A_LETTERS.iter()).any(|&(from, to)| (from..=to).contains(&u32::from(c))))
}

/// The one-cell stand-in an ambiguous-wide terminal is sent for `symbol` (10 §10's table, T38),
/// where it is sopen's own: box lines `+`, `-`, `=` and `|`, blocks and shades `#`, the arrows
/// `^ v < > - |`, the cut's `…` `~`, `·` and the CP437 table's other symbols `.`; `None` for any
/// other glyph — one cell wide everywhere (ASCII, `░ ► ◄ ◙ »`), two everywhere (Hangul,
/// U+1F3B5), or a letter. The printer sends it only for a cell of sopen's chrome ([`chrome`]:
/// frames, scroll bars, the cut); the rest is content, laid in two cells as written
/// ([`for_ambiguous_wide`]). A viewer that knows a cell is a CP437 glyph substitutes it itself
/// (X3-text, X3-hex).
pub(crate) fn narrow(symbol: &str) -> Option<&'static str> {
    let mut chars = symbol.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if !ambiguous(c) {
        return None;
    }
    Some(match c {
        '─' | '↔' => "-",
        '═' => "=",
        '│' | '║' | '↕' => "|",
        '\u{2500}'..='\u{257f}' => "+",
        '\u{2580}'..='\u{259f}' | '■' => "#",
        '↑' | '▲' => "^",
        '↓' | '▼' => "v",
        '←' => "<",
        '→' => ">",
        '…' => "~",
        c if !c.is_alphabetic() && (0..=255).any(|b| chrome::cp437(b) == c) => ".",
        _ => return None,
    })
}

/// `screen` as an ambiguous-wide terminal is sent it (10 §10, T38), every cell in its own column:
/// a glyph of sopen's chrome ([`chrome`]) that such a terminal draws in two cells is [`narrow`]'s
/// stand-in; any other glyph of ambiguous width is content and is laid in two cells, its run
/// ([`lay_run`]) making room for it. The cell a glyph's second half covers holds no symbol (`""`:
/// never printed). With it, row by row, the grid's column each of the terminal's cells shows
/// ([`Term::grid_column`]: where a click lands).
fn for_ambiguous_wide(screen: &Screen) -> (Screen, Vec<Vec<u16>>) {
    let mut out = screen.clone();
    let a = out.buf.area;
    let mut columns = vec![];
    for y in a.top()..a.bottom() {
        let mut row = Row {
            units: glyphs(&screen.buf, y),
            shown: (a.left()..a.right()).collect(),
            place: (a.left()..a.right()).collect(),
        };
        for run in runs_of(&row.units) {
            lay_run(&mut out.buf, &mut row, y, run);
        }
        if let Some(c) = out.caret.as_mut().filter(|c| c.y == y) {
            c.x = row.place[usize::from(c.x - a.left())].min(a.right() - 1);
        }
        columns.push(row.shown);
    }
    (out, columns)
}

/// One glyph of a row as the grid has it ([`glyphs`]): its cells (a wide glyph's second one too),
/// where it starts, and how it is sent to an ambiguous-wide terminal.
struct Glyph {
    cells: Vec<ratatui_core::buffer::Cell>,
    x: u16,
    /// The cells it takes there: two for a wide glyph and for a letter of ambiguous width.
    sent: u16,
    /// A frame's cell: a run ends at it.
    frame: bool,
    blank: bool,
}

/// A row being laid: its glyphs, the grid's column each of the terminal's cells shows, and the
/// terminal's cell each of the grid's columns is shown in (where the caret goes).
struct Row {
    units: Vec<Glyph>,
    shown: Vec<u16>,
    place: Vec<u16>,
}

/// Row `y` of `buf` as whole glyphs — a wide one with its second cell — each with its stand-in
/// already where it is chrome ([`chrome`], [`narrow`]). A letter of ambiguous width followed by a
/// cell with no symbol — its second cell, marked as a printed wide glyph's is, by a screen that
/// lays it in two cells itself (`cells::put_laid`: a field, a message field) — is one glyph of
/// both: it takes no blank, and nothing after it moves (F-wide-rest). A mark a later write left
/// without its letter (a frame's line over the letter, a layer's clip between them) is a blank in
/// its own pen, printed as any.
fn glyphs(buf: &Buffer, y: u16) -> Vec<Glyph> {
    let a = buf.area;
    let mut out = vec![];
    let mut x = a.left();
    while x < a.right() {
        let cell = &buf[(x, y)];
        let mut width = (cells::width(cell.symbol()) as u16)
            .clamp(1, 2)
            .min(a.right() - x);
        let symbol = cell.symbol().to_string();
        let chrome = chrome(buf, x, y);
        let letter = width == 1 && !chrome && symbol.chars().next().is_some_and(ambiguous);
        if letter && x + 1 < a.right() && buf[(x + 1, y)].symbol().is_empty() {
            width = 2;
        }
        let mut cells: Vec<_> = (x..x + width).map(|k| buf[(k, y)].clone()).collect();
        let orphan = symbol.is_empty();
        if orphan {
            cells[0].set_symbol(" ");
        }
        let mut sent = width;
        if width == 1 && symbol.chars().next().is_some_and(ambiguous) {
            match narrow(&symbol).filter(|_| chrome) {
                Some(stand_in) => {
                    cells[0].set_symbol(stand_in);
                }
                None => sent = 2,
            }
        }
        out.push(Glyph {
            frame: chrome && cells::frame_cell(&symbol, colour(cell.fg), colour(cell.bg)),
            blank: (symbol == " " || orphan) && width == 1,
            cells,
            x,
            sent,
        });
        x += width;
    }
    out
}

/// Whether the cell at (`x`, `y`) of `buf` is sopen's own chrome, which §10's stand-ins are for
/// (content is not substituted, 10 §10): the cut's `…`, or a frame's cell — a box line or block,
/// a scroll bar's arrow ([`cells::frame_cell`]) — but for a box line between two glyphs of its
/// colours that are no blank and no frame's, judged whole (a wide one's second cell is no
/// blank), which is a name's (`a─b`, `한─b`).
pub(crate) fn chrome(buf: &Buffer, x: u16, y: u16) -> bool {
    let cell = &buf[(x, y)];
    let symbol = cell.symbol();
    if symbol == "…" {
        return true;
    }
    if !cells::frame_cell(symbol, colour(cell.fg), colour(cell.bg)) {
        return false;
    }
    let a = buf.area;
    // The glyphs on either side, whole: the one before may be a wide glyph, or a letter laid in
    // two cells with its mark ([`glyphs`]), `x - 1` its second cell.
    let wide_before = x >= a.left() + 2
        && (cells::width(buf[(x - 2, y)].symbol()) > 1 || buf[(x - 1, y)].symbol().is_empty());
    let before = if wide_before {
        x.checked_sub(2)
    } else {
        x.checked_sub(1)
    };
    let letter = |k: u16| {
        let c = &buf[(k, y)];
        (c.fg, c.bg) == (cell.fg, cell.bg) && name_glyph(c.symbol())
    };
    let inside =
        before.is_some_and(|k| k >= a.left() && letter(k)) && x + 1 < a.right() && letter(x + 1);
    !inside
}

/// `text`, a text in one pen, as this printer sends it where [`chrome`] would take a box line or
/// block in it for sopen's own — one not between two glyphs that are no blank and no frame's, the
/// text's ends counting as neither — that glyph's stand-in ([`narrow`]) already: put so, it no
/// longer ends the run ([`runs_of`]), and the letters before it reach the blanks after it, the
/// terminal showing what the printer would have sent there, uncut (F-wide-rest). One a cell
/// wide everywhere (`╌ ╴ ░ ▖`), which the printer sends as it is but still takes for a frame's,
/// gets [`one_cell`]'s only where a letter before it in its run is laid in two cells, and so
/// needs a blank beyond it; elsewhere it stays as written, as the printer sends it. A box line
/// between two letters (`a─b`, [`name_glyph`]) is a name's and stays.
pub(crate) fn stand_ins(text: &str) -> std::borrow::Cow<'_, str> {
    use unicode_segmentation::UnicodeSegmentation;
    if !text.chars().any(cells::frame_glyph) {
        return std::borrow::Cow::Borrowed(text);
    }
    // The glyphs as cells take them: one of no width (U+200B), or with a control character, is
    // in none ([`cells::put`]), so it is no neighbour.
    let all: Vec<&str> = text.graphemes(true).collect();
    let placed = |g: &str| !g.contains(char::is_control) && cells::width(g) > 0;
    let near = |from: usize, back: bool| -> Option<&str> {
        let mut k = from;
        loop {
            k = if back { k.checked_sub(1)? } else { k + 1 };
            let g = *all.get(k)?;
            if placed(g) {
                return Some(g);
            }
        }
    };
    let mut out = String::with_capacity(text.len());
    // A letter laid in two cells since the run began, which needs a blank after it.
    let mut needs_room = false;
    for (i, &g) in all.iter().enumerate() {
        let c = g.chars().next().filter(|_| g.chars().count() == 1);
        let line = c.is_some_and(cells::frame_glyph) && placed(g) && {
            let inside =
                near(i, true).is_some_and(name_glyph) && near(i, false).is_some_and(name_glyph);
            !inside
        };
        if !line {
            needs_room |= c.is_some_and(ambiguous) && !c.is_some_and(cells::frame_glyph);
            out.push_str(g);
            continue;
        }
        // The printer sends §10's stand-in for one of ambiguous width anyway; one a cell wide
        // everywhere it sends as it is, so it gets one only where a letter before it in its run
        // needs a blank beyond it — else it stays, and ends the run.
        match narrow(g).or_else(|| c.and_then(one_cell).filter(|_| needs_room)) {
            Some(stand_in) => out.push_str(stand_in),
            None => {
                out.push_str(g);
                needs_room = false;
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Whether `symbol` is a glyph a box line between two of is a name's (`a─b`): no blank and no
/// frame's glyph. [`chrome`] asks it of the cells either side, in the line's colours; [`stand_ins`]
/// of the glyphs either side as cells take them — one rule (F-wide-rest).
fn name_glyph(symbol: &str) -> bool {
    !symbol.trim().is_empty() && !symbol.chars().any(cells::frame_glyph)
}

/// The stand-in of the one glyph `g` where it is a box line or block — [`narrow`]'s, or
/// [`one_cell`]'s for one a cell wide everywhere — wherever it stands: what a field draws for it,
/// laying its text glyph by glyph with no frame around it (F-wide-rest).
pub(crate) fn stand_in(g: &str) -> Option<&'static str> {
    let mut chars = g.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if !cells::frame_glyph(c) {
        return None;
    }
    narrow(g).or_else(|| one_cell(c))
}

/// The stand-in [`stand_ins`] puts for a box line or block one cell wide everywhere — `╌ ╍ ╎ ╏`,
/// the half lines `╴ … ╿`, `▐ ░` and the quadrants, of no ambiguous width, so [`narrow`] has none
/// — which the printer sends as it is yet takes for a frame's ([`chrome`]), ending its run: in
/// [`narrow`]'s manner, a line along the row `-`, one across it `|`, a block `#` — but the light
/// shade `░` `.`, so a progress bar's empty part (`█▓░`, whose other glyphs are `#`) still shows.
fn one_cell(c: char) -> Option<&'static str> {
    Some(match c {
        '╌' | '╍' | '╴' | '╶' | '╸' | '╺' | '╼' | '╾' => "-",
        '╎' | '╏' | '╵' | '╷' | '╹' | '╻' | '╽' | '╿' => "|",
        '░' => ".",
        '\u{2590}' | '\u{2596}'..='\u{259f}' => "#",
        _ => return None,
    })
}

/// The runs of a row's glyphs, each laid on its own ([`lay_run`]): a glyph and those after it in
/// its pair of colours up to a frame's cell; a frame's cell alone.
fn runs_of(units: &[Glyph]) -> Vec<std::ops::Range<usize>> {
    let ours =
        |u: &Glyph, v: &Glyph| (u.cells[0].fg, u.cells[0].bg) == (v.cells[0].fg, v.cells[0].bg);
    let mut out = vec![];
    let mut i = 0;
    while i < units.len() {
        let mut j = i;
        while j < units.len() && !units[j].frame && ours(&units[i], &units[j]) {
            j += 1;
        }
        if j == i {
            j += 1;
        }
        out.push(i..j);
        i = j;
    }
    out
}

/// The blanks of the run `units` that its letters laid in two cells take ([`lay_run`]), and
/// whether it is cut all the same: a letter with no such blank left after it.
fn room_taken(units: &[Glyph]) -> (Vec<bool>, bool) {
    let room: u16 = units.iter().map(|u| u.cells.len() as u16).sum();
    let mut gone = vec![false; units.len()];
    let mut need: u16 = units.iter().map(|u| u.sent).sum();
    for i in 0..units.len() {
        if need <= room {
            break;
        }
        if units[i].sent <= units[i].cells.len() as u16 {
            continue;
        }
        let ends_word = |k: usize| units[k].blank && (k + 1 == units.len() || units[k + 1].blank);
        if let Some(k) = (i + 1..units.len()).find(|&k| !gone[k] && ends_word(k)) {
            gone[k] = true;
            need -= 1;
        }
    }
    (gone, need > room)
}

/// Whether row `y` of `buf` prints whole in an ambiguous-wide terminal: no run of it is cut
/// ([`lay_run`]), every letter laid in two cells finding a blank to take. What a dialog asks of a
/// line it shows whole before Run (F-wide-cut) — the printer's own walk, so a run ended early (a
/// box line taken for a frame, [`chrome`]) is judged as it prints.
pub(crate) fn prints_whole(buf: &Buffer, y: u16) -> bool {
    let units = glyphs(buf, y);
    (runs_of(&units).into_iter()).all(|run| !room_taken(&units[run]).1)
}

/// The cells an ambiguous-wide terminal lays `glyph` in as content, the grid giving it `cells`
/// ([`glyphs`]): two for a glyph one cell wide of ambiguous width ([`ambiguous`]) but the cut's
/// `…`, which is always chrome, sent as `~`; else `cells`. A box line elsewhere than between two
/// letters is chrome too, sent in one cell, and ends its run: counted two here, its run's end is
/// [`prints_whole`]'s to judge.
pub(crate) fn laid_cells(glyph: &str, cells: usize) -> usize {
    match cells == 1 && glyph != "…" && glyph.chars().next().is_some_and(ambiguous) {
        true => 2,
        false => cells,
    }
}

/// Lays the glyphs `run` of `row` (a stretch of one pair of colours, or a frame's cell) into
/// `buf` at their own cells, so that no glyph after them leaves its column: a letter laid in two
/// cells takes the room of the run's first blank after it that ends a word — before another
/// blank, or the run's last glyph — never a wide glyph's second cell nor the space between two
/// words; a run with no such blank is cut, a cell earlier, with `~` (01 §3a) — a wide glyph whole,
/// never half.
fn lay_run(buf: &mut Buffer, row: &mut Row, y: u16, run: std::ops::Range<usize>) {
    let units = &row.units[run.clone()];
    let start = units[0].x;
    let room: u16 = units.iter().map(|u| u.cells.len() as u16).sum();
    let (gone, cut) = room_taken(units);
    let kept: Vec<usize> = (0..units.len()).filter(|&k| !gone[k]).collect();
    let left = buf.area.left();
    let mut at = start;
    let idx = |at: u16| usize::from(at - left);
    let mut cut_at = None;
    for &k in &kept {
        let u = &units[k];
        if cut && at + u.sent + 1 > start + room {
            cut_at = Some(k);
            break;
        }
        for (n, cell) in u.cells.iter().enumerate() {
            let x = at + n as u16;
            buf[(x, y)] = cell.clone();
            if n > 0 {
                buf[(x, y)].set_symbol("");
            }
            row.shown[idx(x)] = u.x + n as u16;
        }
        if u.sent > u.cells.len() as u16 {
            // A letter laid in two cells: its second shows its own column.
            let x = at + 1;
            buf[(x, y)] = u.cells[0].clone();
            buf[(x, y)].set_symbol("");
            row.shown[idx(x)] = u.x;
        }
        for n in 0..u.cells.len() as u16 {
            row.place[usize::from(u.x + n - left)] = at + n.min(u.sent - 1);
        }
        at += u.sent;
    }
    if let Some(first) = cut_at {
        // The cut: `~` in the run's colours, then blanks to its end.
        let pen = units[first].cells[0].clone();
        for x in at..start + room {
            buf[(x, y)] = pen.clone();
            buf[(x, y)].set_symbol(if x == at { "~" } else { " " });
            row.shown[idx(x)] = x.max(units[first].x).min(start + room - 1);
        }
        for u in &units[first..] {
            for n in 0..u.cells.len() as u16 {
                row.place[usize::from(u.x + n - left)] = at;
            }
        }
    }
    for (k, u) in units.iter().enumerate() {
        if gone[k] {
            // A blank given up: where the next glyph is shown.
            let next = (k + 1..units.len()).find(|&n| !gone[n]);
            let to = next.map_or(start + room - 1, |n| {
                row.place[usize::from(units[n].x - left)]
            });
            row.place[usize::from(u.x - left)] = to.min(start + room - 1);
        }
    }
}

/// A cell's colour as egui's, when it is RGB.
fn colour(c: Color) -> Option<egui::Color32> {
    match c {
        Color::Rgb(r, g, b) => Some(egui::Color32::from_rgb(r, g, b)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// The receipt (10 §15): `SOPEN_CELLS`.

/// The attribute table's keys, in the order they are given; past 62 pairs of colours a key is
/// two of them (and so on).
const KEYS: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// The `SOPEN_CELLS` receipt of `screen` (10 §15): one format for both backends, so that the
/// receipts of one screen are the same bytes and TS-1 is a diff of two files.
///
/// - `sopen cells <cols>x<rows> caret <x>,<y>` (`caret none`), then a line per row: its text, a
///   wide glyph once (it takes two cells), every blank kept.
/// - `attributes <n>`, then a line per row of `n`-character keys, one per cell (a wide glyph's
///   second cell has its first's, as a terminal paints it), then a line per key in the order the
///   keys first appear: the key, its foreground and its background as `rrggbb`.
///
/// The cells of `masked` — the title row from the mode button's place to its end ([`mode_cells`]):
/// `[GUI]` in the terminal, none in a window started directly, the one difference 10 §5 allows,
/// and the clock, which differs between two runs — are blanks in their colours. The grid is the one
/// both backends lay: an ambiguous-wide terminal's stand-ins ([`narrow`]) are its printing's.
pub(crate) fn cells_text(screen: &Screen, masked: Option<Cells>) -> String {
    let mut buf = screen.buf.clone();
    // A laid letter's mark (no symbol, [`glyphs`]) reads as the blank it prints: a row has a
    // grapheme a cell, as for a wide glyph's two.
    for cell in buf.content.iter_mut().filter(|c| c.symbol().is_empty()) {
        cell.set_symbol(" ");
    }
    if let Some(r) = masked.map(|r| r.intersection(buf.area)) {
        for y in r.top()..r.bottom() {
            for x in r.left()..r.right() {
                buf[(x, y)].set_symbol(" ");
            }
        }
    }
    let a = buf.area;
    let caret = screen
        .caret
        .map_or_else(|| "none".to_string(), |c| format!("{},{}", c.x, c.y));
    let mut out = format!("sopen cells {}x{} caret {caret}\n", a.width, a.height);
    for y in a.top()..a.bottom() {
        out.push_str(&cells::row_text(&buf, y).0);
        out.push('\n');
    }
    let mut pairs: Vec<(Color, Color)> = vec![];
    let mut seen = std::collections::HashMap::new();
    let mut keyed = Vec::with_capacity(buf.content.len());
    for y in a.top()..a.bottom() {
        for x in a.left()..a.right() {
            let pair = (buf[(x, y)].fg, buf[(x, y)].bg);
            keyed.push(*seen.entry(pair).or_insert_with(|| {
                pairs.push(pair);
                pairs.len() - 1
            }));
        }
    }
    let mut n = 1;
    while KEYS.len().pow(n) < pairs.len() {
        n += 1;
    }
    let key = |i: usize| -> String {
        (0..n)
            .rev()
            .map(|k| char::from(KEYS[i / KEYS.len().pow(k) % KEYS.len()]))
            .collect()
    };
    out.push_str(&format!("attributes {n}\n"));
    for row in keyed.chunks(usize::from(a.width).max(1)) {
        out.extend(row.iter().map(|&i| key(i)));
        out.push('\n');
    }
    let hex = |c: Color| match c {
        Color::Rgb(r, g, b) => format!("{r:02x}{g:02x}{b:02x}"),
        _ => "------".to_string(),
    };
    for (i, &(fg, bg)) in pairs.iter().enumerate() {
        out.push_str(&format!("{} {} {}\n", key(i), hex(fg), hex(bg)));
    }
    out
}

/// What the window's `SOPEN_CELLS` receipt keeps of one of its passes, taken inside it after its
/// `ui` ([`keep_window_pass`]): the whole cells its content holds, and the texts egui drew — a
/// hand-off box's title.
pub(crate) struct WindowPass {
    pub cols: u16,
    pub rows: u16,
    titles: Vec<(Pos2, String)>,
}

/// The window's pass for its receipt ([`WindowPass`]), from inside it after its `ui`.
pub(crate) fn keep_window_pass(ctx: &egui::Context) -> WindowPass {
    let size = ctx.content_rect().size();
    let whole = |room: f32, cell: f32| (room / cell).floor().max(0.0) as u16;
    let order: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
    let shapes: Vec<egui::epaint::ClippedShape> = ctx.graphics(|g| {
        (order.iter().filter_map(|&l| g.get(l)))
            .flat_map(|list| list.all_entries().cloned())
            .collect()
    });
    WindowPass {
        cols: whole(size.x, CELL.x),
        rows: whole(size.y, CELL.y),
        titles: titles(&shapes),
    }
}

/// The window's `SOPEN_CELLS` receipt (10 §15) of the pass `pass` was taken in, once that pass
/// has ended (before anything of the next is recorded): the cells it painted ([`cells::layers`],
/// recording on) — what its end painted above the window's own, F1's help, included, as the
/// terminal's receipt has it — laid as the terminal lays its own ([`screen_of`]), its mode
/// button's place and clock left out ([`cells_text`], [`mode_cells`]).
pub(crate) fn window_receipt(ctx: &egui::Context, pass: &WindowPass) -> String {
    let (cols, rows) = (pass.cols, pass.rows);
    let screen = screen_of(ctx, &cells::layers(ctx), &pass.titles, cols, rows, None);
    cells_text(&screen, mode_cells(ctx, cols, rows))
}

/// What the receipt leaves blank on a `cols` × `rows` grid, where the last pass drew the title
/// row: one rect from the mode button's place — `[GUI]` here, blank cells in a window started
/// directly — to the row's end, the clock with it ([`chrome::mode_clock_rect`]), so the two
/// backends' receipts of one screen are the same bytes in any minute (X4-tree).
fn mode_cells(ctx: &egui::Context, cols: u16, rows: u16) -> Option<Cells> {
    chrome::mode_clock_rect(ctx).and_then(|r| cells_over(r, cols, rows))
}

/// The `SOPEN_CELLS` receipt of a run of the terminal (10 §15): where it goes, written once the
/// screen has been ready for three passes in a row ([`Backend::run`]'s loop); a screen that has
/// not settled within `limit` (`SOPEN_WATCHDOG`) ends the run with an error, the terminal given
/// back as always.
pub(crate) struct Receipt {
    pub path: PathBuf,
    /// How long the screen may take to settle: the run then ends with an error.
    pub limit: Duration,
    since: Instant,
    /// The passes in a row the screen has been ready for.
    ready: u32,
    /// The line it prints once written.
    pub said: Option<String>,
}

impl Receipt {
    pub fn new(path: PathBuf, limit: Duration) -> Receipt {
        Receipt {
            path,
            limit,
            since: Instant::now(),
            ready: 0,
            said: None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Printing.

/// What has been printed into a terminal, and what prints the next screen there.
pub(crate) struct Term<O: Write> {
    pub out: O,
    truecolor: bool,
    /// The terminal draws a glyph of ambiguous width in two cells: each screen goes through
    /// [`for_ambiguous_wide`], and a row that changed is printed whole.
    pub wide: bool,
    /// The screen as the terminal shows it; `None`: unknown, the next is printed whole.
    shown: Option<Buffer>,
    /// In an ambiguous-wide terminal, row by row, the grid's column each shown cell is of
    /// ([`for_ambiguous_wide`]); empty: each its own.
    columns: Vec<Vec<u16>>,
    /// Where the terminal's cursor is shown (`None`: hidden).
    cursor: Option<Position>,
    /// The protocol drawing pictures over the cells, where one is in force (10 §8): kitty's, or
    /// iTerm2's or sixel, which write them into the cells ([`pictures::Drawer`]).
    pub pictures: Option<pictures::Drawer>,
}

impl<O: Write> Term<O> {
    pub fn new(out: O, truecolor: bool) -> Self {
        Term {
            out,
            truecolor,
            wide: false,
            shown: None,
            columns: vec![],
            cursor: None,
            pictures: None,
        }
    }

    /// The grid's column of the cell the terminal shows at (`x`, `y`): the printer moves cells
    /// for a letter it lays in two in an ambiguous-wide terminal, so a click there lands on the
    /// cell egui drew; elsewhere `x`.
    pub fn grid_column(&self, x: u16, y: u16) -> u16 {
        let row = self.columns.get(usize::from(y));
        row.and_then(|r| r.get(usize::from(x)))
            .copied()
            .unwrap_or(x)
    }

    /// The screen as the last [`Term::draw`] printed it — in an ambiguous-wide terminal as
    /// [`for_ambiguous_wide`] laid it, a letter's second cell sending nothing (the tests).
    #[cfg(test)]
    pub fn shown(&self) -> Option<&Buffer> {
        self.shown.as_ref()
    }

    /// Where the last [`Term::draw`] put the terminal's cursor — in an ambiguous-wide terminal
    /// the caret as [`for_ambiguous_wide`] moved it, at the cell its character is printed in (the
    /// tests).
    #[cfg(test)]
    pub fn cursor(&self) -> Option<Position> {
        self.cursor
    }

    /// The terminal's screen is unknown (entered, resized): the next is printed whole.
    fn forget(&mut self) {
        self.shown = None;
        self.columns.clear();
        self.cursor = None;
    }

    /// An SGR colour: RGB, or its 256-colour index (10 §5).
    fn colour(&self, c: Color, ground: u8) -> String {
        match c {
            Color::Rgb(r, g, b) if self.truecolor => format!("{ground}8;2;{r};{g};{b}"),
            Color::Rgb(r, g, b) => {
                let i = cells::index256(egui::Color32::from_rgb(r, g, b));
                format!("{ground}8;5;{i}")
            }
            _ => format!("{ground}9"),
        }
    }

    /// Prints `next`: the cells that differ from what is shown (all of them when that is not
    /// known), each run from where the cursor stands, a colour change only where the colours
    /// change; then the cursor at the caret, or hidden. In an ambiguous-wide terminal `next` as
    /// [`for_ambiguous_wide`] lays it, and every row that changed whole. Where kitty's protocol is
    /// in force its pictures go around the cells ([`pictures::Kitty::frame`]): what is deleted
    /// before them — every picture before a whole reprint — and what is sent and placed after.
    /// Where iTerm2's or sixel is ([`pictures::inline`]), the cells under each picture it draws
    /// are printed blank in the picture's black and the picture after them; the cells of one no
    /// longer drawn where it was are printed again whatever they hold (its delete).
    pub fn draw(&mut self, next: &Screen) -> io::Result<()> {
        let laid;
        let next = if self.wide {
            let columns;
            (laid, columns) = for_ambiguous_wide(next);
            self.columns = columns;
            &laid
        } else {
            self.columns.clear();
            next
        };
        let mut bytes = String::new();
        let reprint = !matches!(&self.shown, Some(shown) if shown.area == next.buf.area);
        let mut plan = None;
        let after = match self.pictures.as_mut() {
            Some(pictures::Drawer::Kitty(kitty)) => {
                if reprint {
                    bytes.push_str(&kitty.delete_all());
                }
                let (before, after) = kitty.frame(&next.pictures);
                bytes.push_str(&before);
                after
            }
            Some(pictures::Drawer::Inline(inline)) => {
                if reprint {
                    inline.forget();
                }
                let made = inline.plan(&next.pictures, next.buf.area.height);
                for &r in &made.gone {
                    forget_cells(self.shown.as_mut(), r);
                }
                plan = Some(made);
                String::new()
            }
            None => String::new(),
        };
        let blanked;
        let buf = match &plan {
            Some(plan) if !plan.draw.is_empty() => {
                let under = plan.draw.iter().map(|&k| next.pictures[k].at);
                blanked = blank_under(&next.buf, under);
                &blanked
            }
            _ => &next.buf,
        };
        let whole;
        let updates = match &self.shown {
            // The terminal's cursor goes two cells for a glyph the grid has in one: a cell of a
            // row is never printed on its own there.
            Some(shown) if shown.area == buf.area && self.wide => {
                whole = changed_rows(shown, buf);
                whole.iter().map(|&(x, y)| (x, y, &buf[(x, y)])).collect()
            }
            Some(shown) if shown.area == buf.area => shown.diff(buf),
            _ => {
                // The cursor hidden first: where the terminal shows it is not known (a resize),
                // and it stays hidden unless the screen has a caret.
                bytes.push_str("\x1b[?25l\x1b[2J");
                self.cursor = None;
                whole = every_cell(buf);
                whole.iter().map(|&(x, y)| (x, y, &buf[(x, y)])).collect()
            }
        };
        let moved = !updates.is_empty();
        // The cells printed (a glyph's two when it takes two): a picture written into cells
        // under one of them is drawn again.
        let mut printed: Vec<(u16, u16)> = vec![];
        let mut at: Option<(u16, u16)> = None;
        let mut pen: Option<(Color, Color)> = None;
        for (x, y, cell) in updates {
            let symbol = cell.symbol();
            if pen != Some((cell.fg, cell.bg)) {
                let fg = self.colour(cell.fg, 3);
                let bg = self.colour(cell.bg, 4);
                bytes.push_str(&format!("\x1b[{fg};{bg}m"));
                pen = Some((cell.fg, cell.bg));
            }
            // A glyph laid in two cells for an ambiguous-wide terminal: its second cell a blank
            // first, so that one whose table draws it in one cell shows no stale cell there.
            let laid = self.wide
                && cells::width(symbol) == 1
                && (buf.cell((x + 1, y))).is_some_and(|c| c.symbol().is_empty());
            printed.push((x, y));
            if laid || cells::width(symbol) > 1 {
                printed.push((x + 1, y));
            }
            if laid {
                bytes.push_str(&format!("\x1b[{};{}H ", y + 1, x + 2));
                at = None;
            }
            if at != Some((x, y)) {
                bytes.push_str(&format!("\x1b[{};{}H", y + 1, x + 1));
            }
            bytes.push_str(if symbol.is_empty() { " " } else { symbol });
            // Where the cursor went. In an ambiguous-wide terminal only ASCII and a wide glyph
            // are sure (terminals' tables differ on the rest): after any other the next cell is
            // moved to.
            let w = cells::width(symbol) as u16;
            let sure = !self.wide || w > 1 || symbol.is_ascii();
            at = sure.then_some((x + w.max(1), y));
        }
        let after = match (self.pictures.as_mut(), &plan) {
            (Some(pictures::Drawer::Inline(inline)), Some(plan)) => {
                inline.send(&next.pictures, plan, &printed, reprint)
            }
            _ => after,
        };
        // A placement moves the cursor to its cell: the caret is put back after it.
        let moved = moved || !after.is_empty();
        bytes.push_str(&after);
        match next.caret {
            Some(c) if moved || self.cursor != Some(c) => {
                bytes.push_str(&format!("\x1b[{};{}H", c.y + 1, c.x + 1));
                if self.cursor.is_none() {
                    bytes.push_str("\x1b[?25h");
                }
            }
            None if self.cursor.is_some() => bytes.push_str("\x1b[?25l"),
            _ => {}
        }
        self.out.write_all(bytes.as_bytes())?;
        self.out.flush()?;
        self.shown = Some(buf.clone());
        self.cursor = next.caret;
        Ok(())
    }

    /// `text` to the terminal's clipboard: OSC 52 (10 §4).
    pub fn copy(&mut self, text: &str) -> io::Result<()> {
        write!(self.out, "\x1b]52;c;{}\x07", base64(text.as_bytes()))?;
        self.out.flush()
    }
}

/// Cells `r` of `shown` (what the terminal shows, when known) forgotten: whatever the next screen
/// holds there differs, so it is printed — the delete of a picture written into them
/// ([`pictures::inline`]). A cell the screen never holds: no colour (every screen's cell has an
/// RGB one).
fn forget_cells(shown: Option<&mut Buffer>, r: Cells) {
    let Some(shown) = shown else {
        return;
    };
    let r = r.intersection(shown.area);
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            shown[(x, y)] = ratatui_core::buffer::Cell::default();
        }
    }
}

/// `buf` with each of cells `under` a blank in the picture's black: under a picture written into
/// the cells, which a picture's margin or a band it draws short shows.
fn blank_under(buf: &Buffer, under: impl Iterator<Item = Cells>) -> Buffer {
    let mut out = buf.clone();
    let back = chrome::PALETTE.picture_back;
    for r in under {
        cells::fill(&mut out, r.intersection(buf.area), Pen::new(back, back));
    }
    out
}

/// Every cell of `buf` that starts a glyph, row by row — a wide glyph's second cell left out, and
/// a cell with no symbol (another's second half, [`for_ambiguous_wide`]).
fn every_cell(buf: &Buffer) -> Vec<(u16, u16)> {
    let a = buf.area;
    let mut out = vec![];
    for y in a.top()..a.bottom() {
        let mut x = a.left();
        while x < a.right() {
            if !buf[(x, y)].symbol().is_empty() {
                out.push((x, y));
            }
            x += (cells::width(buf[(x, y)].symbol()) as u16).clamp(1, 2);
        }
    }
    out
}

/// [`every_cell`] of `next` in the rows where it differs from `shown`.
fn changed_rows(shown: &Buffer, next: &Buffer) -> Vec<(u16, u16)> {
    let a = next.area;
    let changed: Vec<bool> = (a.top()..a.bottom())
        .map(|y| (a.left()..a.right()).any(|x| shown[(x, y)] != next[(x, y)]))
        .collect();
    let row = |y: u16| usize::from(y - a.top());
    (every_cell(next).into_iter())
        .filter(|&(_, y)| changed[row(y)])
        .collect()
}

/// `bytes` in base64 (RFC 4648, padded), as OSC 52 carries them.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ABC[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The loop.

/// How a run of the terminal ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// The browser closed (Cmd/Ctrl+Q, its own close), as a window closes.
    Closed,
    /// A signal ([`Tty::stopped`]).
    Signal(i32),
}

/// One pass's word to the loop.
struct Passed {
    /// A close went through: the browser ends.
    closed: bool,
    /// The switch was asked for (F12, Alt+G).
    switch: bool,
    /// When egui wants the next pass.
    repaint: Duration,
}

/// The terminal backend: a terminal, the bytes going to it, the context its passes run in.
pub(crate) struct Backend<T: Tty, O: Write> {
    pub tty: T,
    pub term: Term<O>,
    pub ctx: egui::Context,
    input: TermInput,
    /// The grid: the terminal's size in cells.
    pub size: (u16, u16),
    /// What the terminal answered at start (asked once, [`probe`]).
    probed: Option<Probed>,
    /// The owner's pictures (`SOPEN_PICTURES`, the config's `pictures`), read at start; and
    /// what the pick reads of the environment (10 §8, T20: none in a test's backend).
    pub pictures_set: Option<pictures::Pick>,
    pub env: pictures::Env,
    /// The pictures in force, picked once the probe has answered ([`pictures::pick`]).
    pub pick: Option<pictures::Pick>,
    /// The screen in force (10 §8, T12), read once a run at start ([`screen::of_process`]): none
    /// in a test's backend unless the test gives one.
    pub screen_in_force: Option<screen::InForce>,
    /// The kitty flag is pushed now.
    pushed: bool,
    /// The terminal is held (raw mode, the alternate screen, the modes).
    held: bool,
    /// The cell the left button was last reported down at, until its release ([`Backend::take`]).
    button: Option<Position>,
    /// A close the last pass asked for, delivered with the next one.
    close_pending: bool,
    /// The backend's own line on the status row (a switch that did not happen), until the next
    /// key or click.
    said: Option<String>,
    /// The hand-off boxes the last screen showed, and the cells its regions' stand-ins showed
    /// in: a click on one is the switch.
    hand_offs: Vec<Cells>,
    /// The texts egui itself drew in the last pass (not a cell's glyph), where: a hand-off box's
    /// title is the pane's or the dialog's own.
    titles: Vec<(Pos2, String)>,
    /// `SOPEN_CELLS` (10 §15): the receipt the run writes once the screen has settled, then ends.
    pub receipt: Option<Receipt>,
    /// `SOPEN_STATE`'s `help=1`: F1 is still to be pressed once the screen is ready.
    pub help_first: bool,
    /// Whether a switch the window held back may go now (10 §7.4: the job it waited for ended,
    /// the Save chosen landed): looked at after every pass, which then switches as F12 does.
    pub switch_due: Option<Box<dyn FnMut() -> bool>>,
    /// When a repaint asked for since the last look wants its pass — from any thread
    /// (`Context::set_request_repaint_callback`): a worker done while the terminal is idle.
    asked: Arc<Mutex<Option<Instant>>>,
    /// The passes' clock: `offset` + the time since the backend was made.
    started: Instant,
    pub offset: f64,
}

impl<T: Tty, O: Write> Backend<T, O> {
    /// The backend on `tty` writing `out`, its passes in `ctx` (in the skin already:
    /// [`chrome::install`]), which it marks as the terminal's (Alt+digits and Alt+G, §9) and
    /// records cells in.
    pub fn new(tty: T, out: O, ctx: egui::Context, truecolor: bool) -> Self {
        cells::set_recording(&ctx, true);
        super::mark_terminal(&ctx);
        let asked: Arc<Mutex<Option<Instant>>> = Arc::default();
        let tell = asked.clone();
        ctx.set_request_repaint_callback(move |info| {
            // A delay past what an `Instant` holds is no deadline.
            let Some(at) = Instant::now().checked_add(info.delay.max(IDLE_FLOOR)) else {
                return;
            };
            let mut asked = tell.lock().unwrap_or_else(|p| p.into_inner());
            *asked = Some(asked.map_or(at, |was| was.min(at)));
        });
        Backend {
            tty,
            term: Term::new(out, truecolor),
            ctx,
            input: TermInput::new(cfg!(target_os = "macos")),
            size: (80, 24),
            probed: None,
            pictures_set: None,
            env: pictures::Env::default(),
            pick: None,
            screen_in_force: None,
            pushed: false,
            held: false,
            button: None,
            close_pending: false,
            said: None,
            hand_offs: vec![],
            titles: vec![],
            receipt: None,
            help_first: false,
            switch_due: None,
            asked,
            started: Instant::now(),
            offset: 0.0,
        }
    }

    /// The grid in points: the size a window opened by the switch gets (T16).
    pub fn points(&self) -> [f32; 2] {
        [
            f32::from(self.size.0) * CELL.x,
            f32::from(self.size.1) * CELL.y,
        ]
    }

    /// Takes the terminal (see the module's header): raw mode, the modes, the size; the first
    /// time the start's one round trip ([`probe`]: the ambiguous width, the kitty keyboard
    /// protocol, kitty's graphics and the cell's size, on the alternate screen, which the first
    /// print clears) and the pictures picked from it ([`pictures::pick`], the help told its line);
    /// the kitty flag where the terminal answers; its unread input dropped. A terminal that hung
    /// up meanwhile is asked nothing more. One that fails once raw mode is on is given back at
    /// once ([`Self::leave`]).
    pub fn enter(&mut self) -> io::Result<()> {
        self.tty.raw(true)?;
        self.held = true;
        let entered = self.enter_held();
        if entered.is_err() {
            self.leave();
        }
        entered
    }

    /// [`Self::enter`] once raw mode is on.
    fn enter_held(&mut self) -> io::Result<()> {
        if let Ok((cols, rows)) = self.tty.size() {
            if cols > 0 && rows > 0 {
                self.size = (cols, rows);
            }
        }
        self.term.out.write_all(ENTER.as_bytes())?;
        // The probe writes past the buffer: what is in it goes first.
        self.term.out.flush()?;
        let probed = match self.probed {
            Some(probed) => probed,
            None => *self.probed.insert(self.tty.probe()),
        };
        // A terminal that hung up meanwhile is asked nothing more: the loop ends the run.
        if self.tty.stopped().is_some() {
            return Ok(());
        }
        self.term.wide = probed.ambiguous;
        cells::set_ambiguous_wide(&self.ctx, self.term.wide);
        let mut answers = probed.pictures;
        answers.window = pictures::of_winsize(self.tty.pixels());
        let (env, set) = (&self.env, self.pictures_set);
        let pick = *self
            .pick
            .get_or_insert_with(|| pictures::pick(answers, env, set));
        let screen = self.screen_in_force;
        let lines = [Some(pick.line()), screen.map(|s| s.line())];
        super::help::set_terminal_lines(&self.ctx, lines.into_iter().flatten().collect());
        screen::set(&self.ctx, screen);
        let cell = self.picture_cell(pick.pictures, false);
        pictures::set_cell(&self.ctx, Some(cell));
        match self.term.pictures.as_mut() {
            Some(drawer) => drawer.set_cell(cell),
            None => self.term.pictures = pictures::Drawer::of(pick.pictures, cell),
        }
        if pick.pictures == crate::config::Pictures::Blocks {
            pictures::blocks::set(&self.ctx, Some(cell));
        }
        if probed.kitty {
            self.term.out.write_all(KITTY_PUSH.as_bytes())?;
            self.pushed = true;
        }
        self.term.out.flush()?;
        self.tty.drop_input();
        self.term.forget();
        Ok(())
    }

    /// Gives the terminal back as it was (T19, TL-1): once, every write's error ignored — every
    /// picture deleted first, where a protocol draws them over the cells.
    pub fn leave(&mut self) {
        if !std::mem::take(&mut self.held) {
            return;
        }
        // A button held now is let go elsewhere (`gui::gestures_ended`).
        self.button = None;
        let mut bytes = String::new();
        if let Some(drawer) = self.term.pictures.as_mut() {
            bytes.push_str(&drawer.leave());
        }
        if std::mem::take(&mut self.pushed) {
            bytes.push_str(KITTY_POP);
        }
        bytes.push_str(LEAVE);
        let _ = self.term.out.write_all(bytes.as_bytes());
        let _ = self.term.out.flush();
        let _ = self.tty.raw(false);
        self.term.forget();
        super::help::set_terminal_lines(&self.ctx, vec![]);
        screen::set(&self.ctx, None);
        pictures::set_cell(&self.ctx, None);
    }

    fn now(&self) -> f64 {
        self.offset + self.started.elapsed().as_secs_f64()
    }

    /// The cell's size in pixels `pictures` draws with (10 §8): kitty's the answer to `CSI 16 t`,
    /// else the window size's ([`pictures::cell_size`]; after a resize the window size's first,
    /// [`pictures::resized_cell_size`]); iTerm2's and half blocks' alike, `ReportCellSize`'s
    /// standing in for `CSI 16 t`'s; sixel's the smallest each way of all that were said, the
    /// window size's as it is now ([`pictures::Answers::sixel_cell`]), else 8 × 16.
    fn picture_cell(&mut self, pictures: crate::config::Pictures, resized: bool) -> (u16, u16) {
        let answers = self.probed.map(|p| p.pictures).unwrap_or_default();
        let winsize = self.tty.pixels();
        let answer = match pictures {
            crate::config::Pictures::Kitty => answers.cell,
            _ => answers.cell.or(answers.reported),
        };
        match pictures {
            crate::config::Pictures::Sixel => {
                let now = pictures::Answers {
                    window: pictures::of_winsize(winsize),
                    ..answers
                };
                now.sixel_cell().unwrap_or(pictures::CELL_PX)
            }
            _ if resized => pictures::resized_cell_size(answer, winsize),
            _ => pictures::cell_size(answer, winsize),
        }
    }

    /// One pass of `win` with `events`, as the shell runs a window's (and the test kit's driver
    /// in its `as_shell` mode): a close asked for in one pass is delivered with the next, the
    /// shell's part of closing runs first ([`super::closing`]); what egui asked of the platform
    /// is done — a copy goes to the terminal's clipboard.
    fn pass<W: Window + ?Sized>(
        &mut self,
        win: &mut W,
        events: Vec<egui::Event>,
    ) -> io::Result<Passed> {
        let (cols, rows) = self.size;
        let size = Vec2::new(f32::from(cols) * CELL.x, f32::from(rows) * CELL.y);
        // The modifiers come as the translator reports their changes (`ModifiersChanged`), never
        // with every pass: a pass with any event makes egui ask for another at once, and an idle
        // terminal would run one every few milliseconds.
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(self.now()),
            max_texture_side: Some(8192),
            events,
            focused: self.input.focused(),
            ..Default::default()
        };
        let delivered = std::mem::take(&mut self.close_pending);
        if delivered {
            (raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .events)
                .push(egui::ViewportEvent::Close);
        }
        chrome::set_mode_button(&self.ctx, "[GUI]");
        let mut out = self.ctx.run_ui(raw, |ui| {
            // Only the cells of the pass whose shapes come out: egui runs this again after a
            // pass it discards.
            cells::clear(ui.ctx());
            super::closing(ui.ctx(), win, false);
            win.ui(ui);
        });
        // No renderer: the textures stay in the context.
        out.textures_delta.clear();
        for command in std::mem::take(&mut out.platform_output.commands) {
            if let egui::OutputCommand::CopyText(text) = command {
                if text.len() > OSC52_MAX {
                    let kib = text.len().div_ceil(1024);
                    self.said = Some(format!(
                        "too large to copy through the terminal ({kib} KiB)"
                    ));
                } else {
                    self.term.copy(&text)?;
                }
            }
        }
        self.titles = titles(&out.shapes);
        let mut sent = vec![];
        let mut repaint = Duration::MAX;
        for (id, viewport) in std::mem::take(&mut out.viewport_output) {
            if id == egui::ViewportId::ROOT {
                repaint = viewport.repaint_delay;
            }
            sent.extend(viewport.commands);
        }
        let cancelled = sent.contains(&egui::ViewportCommand::CancelClose);
        self.close_pending = sent.contains(&egui::ViewportCommand::Close);
        Ok(Passed {
            closed: delivered && !cancelled,
            switch: super::switch_asked(&self.ctx),
            repaint,
        })
    }

    /// The screen of the last pass ([`screen_of`]), with the backend's line.
    pub fn screen(&self) -> Screen {
        let (cols, rows) = self.size;
        let layers = cells::layers(&self.ctx);
        let said = self.said.as_deref();
        screen_of(&self.ctx, &layers, &self.titles, cols, rows, said)
    }

    /// Prints the last pass's screen.
    pub fn draw(&mut self) -> io::Result<()> {
        let screen = self.screen();
        self.hand_offs = (screen.hand_offs.iter().chain(&screen.regions))
            .copied()
            .collect();
        self.term.draw(&screen)
    }

    /// One crossterm event: egui's events of it, and whether it is a click on a hand-off box
    /// (the switch). A key or a click puts away the backend's line; a resize lays out anew. A
    /// release the terminal never sent comes first ([`Backend::let_go`]).
    /// During a receipt run only a resize is read.
    fn take(&mut self, ev: &CEvent) -> (Vec<egui::Event>, bool) {
        // A receipt is `SOPEN_KEYS`'s alone, as a window's is (10 §15): what the terminal sends
        // goes unread; its size does not.
        if self.receipt.is_some() && !matches!(ev, CEvent::Resize(..)) {
            return (vec![], false);
        }
        // Where the terminal shows the pointer, on the grid (an ambiguous-wide terminal's row
        // can have cells moved: [`Term::grid_column`]).
        let ev = &match ev {
            CEvent::Mouse(m) => CEvent::Mouse(MouseEvent {
                column: self.term.grid_column(m.column, m.row),
                ..*m
            }),
            other => other.clone(),
        };
        let mut events = match ev {
            CEvent::Mouse(m) => self.let_go(m),
            _ => vec![],
        };
        match ev {
            CEvent::Resize(cols, rows) if *cols > 0 && *rows > 0 => {
                self.size = (*cols, *rows);
                self.term.forget();
                // The cell's size again, the window size's first: a font changed size is a resize
                // too, and the start's answer is stale then.
                if let Some(pick) = self.pick {
                    let cell = self.picture_cell(pick.pictures, true);
                    pictures::set_cell(&self.ctx, Some(cell));
                    if let Some(drawer) = self.term.pictures.as_mut() {
                        drawer.set_cell(cell);
                    }
                    if pictures::blocks::of(&self.ctx).is_some() {
                        pictures::blocks::set(&self.ctx, Some(cell));
                    }
                }
            }
            CEvent::Key(k) if k.kind != KeyEventKind::Release => self.said = None,
            CEvent::Mouse(m) if matches!(m.kind, MouseEventKind::Down(_)) => {
                self.said = None;
                let at = Position::new(m.column, m.row);
                let left = m.kind == MouseEventKind::Down(MouseButton::Left);
                // While the key help is open every click is its own (`help::input_hook`).
                let free = !super::help::is_open(&self.ctx);
                // The line between two panes is dragged, a box's border column under it too.
                let line = || {
                    let at = super::term_input::cell_centre(at.x, at.y);
                    super::browser::split::on_line(&self.ctx, at)
                };
                if left && free && self.hand_offs.iter().any(|r| r.contains(at)) && !line() {
                    self.button = None;
                    return (events, true);
                }
            }
            _ => {}
        }
        events.extend(self.input.translate(ev));
        (events, false)
    }

    /// The release of the left button that never came, before what mouse report `m` is. A drag —
    /// of anything: the line between two panes, a scroll bar, a selection — is held by the reports
    /// of moves with the button down and let go by its release, which tmux sends none of where the
    /// button goes up over another pane or its status line. Any other report says it is up: it was
    /// let go where the pointer last was, before the place `m` names moves anything.
    fn let_go(&mut self, m: &MouseEvent) -> Vec<egui::Event> {
        use MouseEventKind::{Down, Drag, Up};
        let at = Position::new(m.column, m.row);
        let held = match m.kind {
            Drag(MouseButton::Left) => {
                self.button = self.button.map(|_| at);
                None
            }
            Up(MouseButton::Left) => {
                self.button = None;
                None
            }
            _ => self.button.take(),
        };
        if m.kind == Down(MouseButton::Left) {
            self.button = Some(at);
        }
        let up = |at: Position| egui::Event::PointerButton {
            pos: super::term_input::cell_centre(at.x, at.y),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: self.input.modifiers(),
        };
        held.map(up).into_iter().collect()
    }

    /// Runs `win` in the terminal until it closes or a signal comes: one pass per event and
    /// whenever egui asks for one, the screen printed once no event is waiting. `switch` is the
    /// switch to the window (F12, Alt+G, a hand-off box): its answer is a line for the status
    /// row (it did not happen) or none. The terminal is taken first and given back whatever
    /// ends the run — a panic in a pass too, which then goes on.
    pub fn run<W: Window + ?Sized>(
        &mut self,
        win: &mut W,
        switch: &mut dyn FnMut(&mut Self) -> io::Result<Option<String>>,
    ) -> io::Result<End> {
        self.enter()?;
        let ran =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.serve(win, switch)));
        self.leave();
        match ran {
            // A terminal gone with its hang-up fails a read or a write: the signal says why.
            Ok(Err(e)) => self.tty.stopped().map(End::Signal).ok_or(e),
            Ok(end) => end,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    fn serve<W: Window + ?Sized>(
        &mut self,
        win: &mut W,
        switch: &mut dyn FnMut(&mut Self) -> io::Result<Option<String>>,
    ) -> io::Result<End> {
        let mut due = Some(Instant::now());
        loop {
            if let Some(signal) = self.tty.stopped() {
                return Ok(End::Signal(signal));
            }
            if let Some(r) = self
                .receipt
                .as_ref()
                .filter(|r| r.since.elapsed() > r.limit)
            {
                return Err(io::Error::other(format!(
                    "the cells hook stalled for {:?}: the screen did not settle",
                    r.limit
                )));
            }
            let wait = due.map_or(TICK, |d| d.saturating_duration_since(Instant::now()));
            let next = self.tty.next(wait.min(TICK))?;
            // A repaint asked for meanwhile, from any thread.
            if let Some(at) = self.asked.lock().unwrap_or_else(|p| p.into_inner()).take() {
                due = Some(due.map_or(at, |d| d.min(at)));
            }
            // A line for the status row from outside the passes: shown by this one.
            let told = self.tty.told();
            if told.is_some() {
                due = Some(Instant::now());
            }
            // A receipt run reads no input but Ctrl+C, which ends it as SIGINT would.
            if self.receipt.is_some() && next.as_ref().is_some_and(ctrl_c) {
                return Ok(End::Signal(libc::SIGINT));
            }
            let (mut events, hand_off) = match next {
                Some(ev) => self.take(&ev),
                None if due.is_some_and(|d| Instant::now() >= d) => (vec![], false),
                None => continue,
            };
            // After the event: a key with it puts away the line before, not this one, which
            // joins whatever is still there.
            if told.is_some() {
                self.said = joined(told.clone(), self.said.take());
            }
            // `help=1`: F1, once the screen is ready, as the window's shell presses it.
            if self.help_first && win.ready() {
                self.help_first = false;
                events.extend([true, false].map(|pressed| egui::Event::Key {
                    key: egui::Key::F1,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }));
            }
            let passed = self.pass(win, events)?;
            if passed.closed {
                return Ok(End::Closed);
            }
            let held = self.switch_due.as_mut().is_some_and(|due| due());
            if passed.switch || hand_off || held {
                // A signal that came during this pass ends the run: no window for it.
                if let Some(signal) = self.tty.stopped() {
                    return Ok(End::Signal(signal));
                }
                // This pass's told line, if any, stays before the switch's own.
                self.said = joined(told, switch(self)?);
                // No pass since this one reached the screen as it was: a switch ran its own on
                // the dimmed screen of one (`cells::set_unseen`).
                cells::set_unseen(&self.ctx);
                due = Some(Instant::now());
                continue;
            }
            // Printed only once no input waits; the screens say whether this pass reached it.
            let printed = !self.tty.pending()?;
            if printed {
                self.draw()?;
            }
            cells::set_presented(&self.ctx, printed);
            // A close asked for is delivered with the next pass, at once (as eframe does).
            let repaint = if self.close_pending {
                Duration::ZERO
            } else {
                passed.repaint.max(IDLE_FLOOR)
            };
            due = Instant::now().checked_add(repaint);
            if let Some(at) = self.asked.lock().unwrap_or_else(|p| p.into_inner()).take() {
                due = Some(due.map_or(at, |d| d.min(at)));
            }
            if self.help_first && win.ready() {
                due = Some(Instant::now());
            }
            if self.take_receipt(&*win, &mut due)? {
                return Ok(End::Closed);
            }
        }
    }

    /// `SOPEN_CELLS` after a pass (10 §15): once the screen has been ready for three passes in a
    /// row — `SOPEN_KEYS` played, nothing on its way, `help=1`'s F1 pressed, as the screenshot
    /// hook waits — the receipt
    /// of the last one is written, and the run ends (true). Meanwhile a ready pass asks for the
    /// next at once: an idle terminal runs none.
    fn take_receipt<W: Window + ?Sized>(
        &mut self,
        win: &W,
        due: &mut Option<Instant>,
    ) -> io::Result<bool> {
        let settled = win.ready() && !self.help_first;
        let ready = match self.receipt.as_mut() {
            Some(r) => {
                r.ready = if settled { r.ready + 1 } else { 0 };
                r.ready
            }
            None => return Ok(false),
        };
        if ready == 0 {
            return Ok(false);
        }
        if ready < 3 {
            *due = Some(Instant::now());
            return Ok(false);
        }
        let (cols, rows) = self.size;
        let text = cells_text(&self.screen(), mode_cells(&self.ctx, cols, rows));
        let Some(r) = self.receipt.as_mut() else {
            return Ok(false);
        };
        std::fs::write(&r.path, text).map_err(|e| {
            io::Error::new(e.kind(), format!("cannot write {}: {e}", r.path.display()))
        })?;
        r.said = Some(format!("cells {} {cols}x{rows}", r.path.display()));
        Ok(true)
    }
}

impl<T: Tty, O: Write> Drop for Backend<T, O> {
    fn drop(&mut self) {
        self.leave();
    }
}

/// Whether `ev` is Ctrl+C pressed.
fn ctrl_c(ev: &CEvent) -> bool {
    matches!(ev, CEvent::Key(k) if k.kind != KeyEventKind::Release
        && k.code == crossterm::event::KeyCode::Char('c')
        && k.modifiers == crossterm::event::KeyModifiers::CONTROL)
}

/// The cells `rect` (points) touches on a `cols` × `rows` grid; `None` when it is off it.
fn cells_over(rect: Rect, cols: u16, rows: u16) -> Option<Cells> {
    let clamp = |v: f32, cell: f32, n: u16| (v / cell).clamp(0.0, f32::from(n));
    let (x0, y0) = (
        clamp(rect.min.x, CELL.x, cols).floor(),
        clamp(rect.min.y, CELL.y, rows).floor(),
    );
    let (x1, y1) = (
        clamp(rect.max.x, CELL.x, cols).ceil(),
        clamp(rect.max.y, CELL.y, rows).ceil(),
    );
    (x1 > x0 && y1 > y0)
        .then(|| Cells::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16))
}

// ---------------------------------------------------------------------------------------------
// The switch (10 §7.1–§7.2).

/// Where the switch opens the window (10 §7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// This machine, which has a display: in this process.
    Here,
    /// Another machine (X2's remote switch).
    Host(String),
    /// This machine, which has no display.
    NoDisplay,
}

/// The run's `--here` and `--target`: with `SOPEN_TARGET` and the config's `target`, read when
/// the owner switches, they say where the window opens (10 §7.1, 01 §4a). For a HOST (§7.3):
/// sopen's state folder (the ssh master's socket), and how a browser is made again on the
/// terminal's place — its folder over a new connection — for the state HOST hands back.
#[derive(Clone, Default)]
pub struct Destination {
    pub here: bool,
    pub target: Option<String>,
    pub state_dir: PathBuf,
    pub fresh: Option<Fresh>,
}

/// A browser's start on the terminal's place, made again ([`Destination::fresh`]).
pub type Fresh = Rc<dyn Fn() -> Result<browser::Start>>;

impl Destination {
    fn place(&self) -> Result<Place> {
        self.place_by(
            crate::forward::target_env,
            || Ok(crate::config::load(&crate::config::path()?)?.target),
            super::display_available(),
        )
    }

    /// [`Destination::place`] with `SOPEN_TARGET`, the config's target and the display given.
    /// The switch skips a `sopen B` session (16 §4, T11): it carries a whole browser, which the
    /// session's protocol cannot — so `origin` as its destination is refused, naming `--here`.
    fn place_by(
        &self,
        env: impl FnOnce() -> Result<Option<String>>,
        config: impl FnOnce() -> Result<Option<String>>,
        display: bool,
    ) -> Result<Place> {
        use crate::forward::Choice;
        let skip_session = || Ok(None::<std::convert::Infallible>);
        let chosen =
            crate::forward::choose(self.here, self.target.as_deref(), skip_session, env, config)?;
        let hostname = crate::forward::hostname();
        Ok(match chosen {
            Choice::Origin => anyhow::bail!(origin_proto::session::ORIGIN_NO_SWITCH),
            Choice::Session(never) => match never {},
            Choice::Host(host) if !crate::forward::is_here(&host, hostname.as_deref()) => {
                Place::Host(host)
            }
            _ if !display => Place::NoDisplay,
            _ => Place::Here,
        })
    }
}

/// What moves with the browser between the terminal's context and the window's: what has the
/// keyboard, and the edit state (cursor, selection) of the field that has it — a context's own,
/// so a dialog's caret would be lost on the way — and F1's help, open where it was scrolled to
/// or closed (the context's too).
#[derive(Clone, Default)]
pub(crate) struct Carry {
    focus: Option<egui::Id>,
    edit: Option<egui::text_edit::TextEditState>,
    help: super::help::Carried,
}

impl Carry {
    pub fn of(ctx: &egui::Context) -> Carry {
        let focus = ctx.memory(|m| m.focused());
        Carry {
            focus,
            edit: focus.and_then(|id| egui::text_edit::TextEditState::load(ctx, id)),
            help: super::help::carried(ctx),
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        super::help::carry_into(ctx, &self.help);
        match self.focus {
            Some(id) => {
                if let Some(edit) = self.edit.clone() {
                    edit.store(ctx, id);
                }
                ctx.memory_mut(|m| m.request_focus(id));
            }
            // Nothing had the keyboard there: nothing has it here either.
            None => ctx.memory_mut(|m| {
                if let Some(had) = m.focused() {
                    m.surrender_focus(had);
                }
            }),
        }
    }
}

/// The browser in the terminal: shared with the window a switch opens.
struct Shared(Rc<RefCell<Browser>>);

impl Window for Shared {
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.0.borrow_mut().ui(ui);
    }

    fn ready(&self) -> bool {
        self.0.borrow().ready()
    }

    fn close_requested(&mut self) -> bool {
        self.0.borrow_mut().close_requested()
    }

    fn keys(&self) -> &'static [FKey] {
        self.0.borrow().keys()
    }
}

/// The browser in a window the switch opened (10 §7.2): F12 there, its title row's `[TUI]`, or
/// any close — the close button, Cmd/Ctrl+Q and +W — ends the window and brings the browser back
/// to the terminal as it is, nothing asked (unsaved edits cross unsaved: one process holds
/// them).
pub(crate) struct Switched {
    browser: Rc<RefCell<Browser>>,
    carry: Rc<RefCell<Carry>>,
    first: bool,
}

impl Window for Switched {
    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.first) {
            self.carry.borrow().apply(&ctx);
            super::gestures_ended(&ctx);
        }
        chrome::set_mode_button(&ctx, "[TUI]");
        self.browser.borrow_mut().ui(ui);
        *self.carry.borrow_mut() = Carry::of(&ctx);
        if super::switch_asked(&ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn ready(&self) -> bool {
        self.browser.borrow().ready()
    }

    fn close_requested(&mut self) -> bool {
        true
    }

    fn keys(&self) -> &'static [FKey] {
        self.browser.borrow().keys()
    }
}

/// The switch from the terminal (10 §7.1–§7.3) to `place`: a HOST is `host`'s — the remote
/// switch ([`remote::to_host`]), the terminal kept; no display is a line for the status row and
/// nothing else; this machine leaves the terminal, says [`IN_A_WINDOW`], runs the browser in
/// `window` and takes the terminal again — its unread input dropped — with the browser as the
/// window left it. A window that did not open is a line (T31).
pub(crate) fn to_window<T: Tty, O: Write>(
    b: &mut Backend<T, O>,
    browser: &Rc<RefCell<Browser>>,
    place: Result<Place>,
    host: impl FnOnce(&mut Backend<T, O>, &str) -> io::Result<Option<String>>,
    window: impl FnOnce(Switched) -> Result<()>,
) -> io::Result<Option<String>> {
    match place {
        Err(e) => return Ok(Some(format!("{e:#}"))),
        Ok(Place::Host(name)) => return host(b, &name),
        Ok(Place::NoDisplay) => return Ok(Some(NO_DISPLAY.to_string())),
        Ok(Place::Here) => {}
    }
    let carry = Rc::new(RefCell::new(Carry::of(&b.ctx)));
    b.leave();
    let _ = writeln!(b.term.out, "{IN_A_WINDOW}");
    let _ = b.term.out.flush();
    let ran = window(Switched {
        browser: browser.clone(),
        carry: carry.clone(),
        first: true,
    });
    b.enter()?;
    carry.borrow().apply(&b.ctx);
    super::gestures_ended(&b.ctx);
    Ok(ran
        .err()
        .map(|e| match e.downcast_ref::<super::NotStarted>() {
            Some(not) => format!(
                "the window did not open: {} — check the display, or set a target",
                not.reason
            ),
            None => format!("the window ended: {e:#}"),
        }))
}

// ---------------------------------------------------------------------------------------------
// The run.

/// A panic on the terminal's thread while it is held: its message, kept by the panic hook to be
/// printed once the terminal is back (on the alternate screen it would go with it).
static HELD_BY: Mutex<Option<(std::thread::ThreadId, Option<String>)>> = Mutex::new(None);

/// The process's panic hook, once: a panic on the thread [`HELD_BY`] names is kept there;
/// every other goes to the hook that was there.
fn keep_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let mut held = HELD_BY.lock().unwrap_or_else(|p| p.into_inner());
            match held.as_mut() {
                Some((id, kept)) if *id == std::thread::current().id() => {
                    *kept = Some(info.to_string());
                }
                _ => {
                    drop(held);
                    before(info);
                }
            }
        }));
    });
}

/// Shows the browser `start` opens in this terminal until it closes (10 §11 row 3) — with
/// `SOPEN_CELLS`, until its receipt is written ([`Receipt`]) — the switch to `to` (§7) on F12,
/// Alt+G or a hand-off box; then waits for what is still writing, as the window's
/// [`browser::open`] does — in every browser a switch to HOST made too. A signal that ended it
/// is the error ([`Signalled`]). The owner's pictures (`SOPEN_PICTURES`, else the config's
/// `pictures`) and the screen ([`screen::of_process`]) are read first: a value of theirs sopen
/// does not know is an error before anything is shown (a config wrong elsewhere is not: the
/// switch says so, as before).
pub fn open(start: browser::Start, hooks: &Hooks, to: Destination) -> Result<Outcome> {
    let set = pictures_setting()?;
    let screen = screen::of_process()?;
    let mut signal = None;
    let shot = hooks.screenshot.clone();
    let limit = Duration::from_secs(super::watchdog_secs());
    let receipt = hooks.cells.clone().map(|path| Receipt::new(path, limit));
    let help = hooks.state.help;
    let fresh = to.fresh.clone();
    let remote = remote::Remote::real(
        to.state_dir.clone(),
        Box::new(move || match &fresh {
            Some(fresh) => fresh(),
            None => anyhow::bail!("this run cannot make its browser again"),
        }),
    );
    let ran = browser::open_on(start, hooks, |title, browser| {
        signal = here(
            title,
            browser,
            &to,
            &remote,
            (shot, receipt, help),
            (set, screen),
        )?;
        Ok(())
    });
    let outcome = finish_made(&remote, ran)?;
    match signal {
        Some(n) => Err(Signalled(n).into()),
        None => Ok(outcome),
    }
}

/// The owner's pictures (10 §8, T20): `SOPEN_PICTURES`, else the config's `pictures` (the file
/// read only then, an error only where `pictures`' own value is wrong: [`crate::config::pictures_at`];
/// no config path, none).
fn pictures_setting() -> Result<Option<pictures::Pick>> {
    let env = std::env::var("SOPEN_PICTURES").ok();
    let config = match (
        env.as_deref().filter(|v| !v.is_empty()),
        crate::config::path(),
    ) {
        (Some(_), _) | (None, Err(_)) => None,
        (None, Ok(path)) => crate::config::pictures_at(&path)?,
    };
    pictures::setting(env.as_deref(), config)
}

/// After the run (`ran`, the first browser's outcome): whatever its end, what the browsers a
/// switch to HOST made still write is waited for, and what they did joins the outcome.
fn finish_made(remote: &remote::Remote, ran: Result<Outcome>) -> Result<Outcome> {
    let made: Vec<Outcome> = remote.made.take().iter().map(|m| m.finish()).collect();
    let mut outcome = ran?;
    for made in made {
        outcome.merge(made);
    }
    Ok(outcome)
}

/// The browser in this terminal; the signal that ended it, if one did. `shot` (the
/// `SOPEN_SCREENSHOT` receipt): a window the switch opens is shot, then closes. `receipt`
/// (`SOPEN_CELLS`): the terminal's screen is written once it has settled, the run ends, and the
/// receipt's line is printed once the terminal is back. `help` (`SOPEN_STATE`'s `help=1`): F1 is
/// pressed once the screen is ready, as in the window. `remote`: the switch to a HOST (§7.3).
/// `set`: the owner's pictures ([`pictures_setting`]); `screen`: the screen in force
/// ([`screen::of_process`]).
fn here(
    title: &str,
    browser: Browser,
    to: &Destination,
    remote: &remote::Remote,
    (shot, receipt, help): (Option<std::path::PathBuf>, Option<Receipt>, bool),
    (set, screen): (Option<pictures::Pick>, screen::InForce),
) -> Result<Option<i32>> {
    let ctx = egui::Context::default();
    chrome::install(&ctx);
    let shared = Rc::new(RefCell::new(browser));
    let truecolor = truecolor(std::env::var("COLORTERM").ok().as_deref());
    let out = io::BufWriter::with_capacity(1 << 16, io::stdout());
    let mut backend = Backend::new(Real::default(), out, ctx, truecolor);
    backend.receipt = receipt;
    backend.help_first = help;
    backend.pictures_set = set;
    backend.env = pictures::Env::of_process();
    backend.screen_in_force = Some(screen);
    let due = shared.clone();
    backend.switch_due = Some(Box::new(move || due.borrow_mut().switch_due()));
    let mut switch = |b: &mut Backend<Real, _>| {
        let size = b.points();
        let hooks = Hooks {
            window_size: Some(size),
            screenshot: shot.clone(),
            ..Hooks::default()
        };
        let host = |b: &mut Backend<Real, _>, host: &str| remote::to_host(b, &shared, host, remote);
        to_window(b, &shared, to.place(), host, |switched| {
            super::run_window(title, size, switched, &hooks)
        })
    };
    keep_panics();
    // Once per run: a signal caught while a switch's window runs (its handlers off then) or
    // between two holds of the terminal is still the run's.
    STOP.store(0, Ordering::SeqCst);
    *HELD_BY.lock().unwrap_or_else(|p| p.into_inner()) = Some((std::thread::current().id(), None));
    let mut tui = Shared(shared.clone());
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        backend.run(&mut tui, &mut switch)
    }));
    let kept = HELD_BY.lock().unwrap_or_else(|p| p.into_inner()).take();
    let written = backend.receipt.as_mut().and_then(|r| r.said.take());
    drop(backend);
    match ran {
        Ok(end) => Ok(match end? {
            End::Closed => {
                if let Some(line) = written {
                    // The terminal is let go: the backend was dropped above.
                    #[allow(clippy::print_stdout)]
                    {
                        println!("{line}");
                    }
                }
                None
            }
            End::Signal(n) => Some(n),
        }),
        Err(panic) => {
            if let Some((_, Some(message))) = kept {
                eprintln!("{message}");
            }
            std::panic::resume_unwind(panic)
        }
    }
}

#[cfg(test)]
mod tests;
