//! Displays (17 §4, PL-display, PL-span): `N` / `Shift+N` move the window, or its full screen, to
//! the next / previous display, and `Shift+F` spans the picture over every display, in the image
//! and media windows.
//!
//! - **The list** ([`Displays`]): winit's monitors, read by the shell for a pass that may want them
//!   ([`wanted`], and every pass of a span) and ordered by their origin — left to right, then top
//!   to bottom, not winit's order ([`listed`]), in the platform's own space ([`Space`]: logical
//!   points on macOS and Wayland, X11's one space of pixels) — with the one the window is on (its
//!   `current_monitor()`) and whether the platform lets a window be placed at all (Wayland does
//!   not). Kept in the pass's context ([`set`], [`of`]), as a terminal keeps its screen
//!   (`term::screen::of`), for that pass only; the test kit puts fake lists there. A terminal's
//!   context has none.
//! - **The keys** ([`keys`]): exactly `N` and `Shift+N`, a held key once; nothing in a terminal
//!   (window-only: [`key_line`] says so) or in a pass without a list. One display says
//!   [`ONE_DISPLAY`]; on Wayland a window not full screen says [`THE_DESKTOP_MOVES_IT`]; else the
//!   next / previous display, around the ends ([`step`]), is asked for ([`Move`]) and named on the
//!   status row ([`line`]) for [`SAID_FOR`] ([`expire`]).
//! - **The move** ([`apply`]) and full screen around it ([`carry`]: entered, the move, left, the
//!   window put back — one sequence for the shell and the test kit): planned ([`plan`]) and done by
//!   a [`Screen`] — the shell's is winit's (`gui::Winit`, after the window's pass, logged by
//!   `SOPEN_FULLSCREEN_LOG`), the test kit's records. Full screen goes to that display, or the
//!   window is centred on it, its size kept where it fits, else shrunk to fit ([`centred`]; winit
//!   gives no work area). Nothing remembers the target: full screen is still asked on the display
//!   the window is on (`Display::Current`), so a display unplugged under it leaves nothing pointing
//!   at it. A full screen moved so and then left on X11 has the window put back on the display it
//!   was on ([`rehome`]): winit would put it at the corner of the display full screen first came
//!   from.
//! - **The span** (`Shift+F`, [`span_key`]): full screen asked on every display
//!   (`Display::Span`) — no change of the window's own full screen — the picture contained in the
//!   displays' bounding box in the list's space and cut into a slice per display ([`span`]). The
//!   window draws its own ([`spanned`], which hands the shell its texture); the shell asks a
//!   borderless viewport over each other display drawing its slice ([`viewports`], the test kit's
//!   rule too, [`Place`] by platform), and the keys typed there reach the window ([`forwarded`]).
//!   The list is read every pass of a span: laid out again as displays go, ended where one is left
//!   ([`span_holds`]).

use super::Status;
use eframe::egui::{self, Key, Modifiers, Pos2, Rect, TextureId, Vec2};
use std::time::Duration;

/// `N` / `Shift+N` / `Shift+F` with one display.
pub const ONE_DISPLAY: &str = "one display";
/// `N` / `Shift+N` while the picture spans every display: nothing to move to.
pub const SPANNING: &str = "spanning every display (Shift+F leaves it)";
/// `N` / `Shift+N` on Wayland, the window not full screen: a client cannot place its window there.
pub const THE_DESKTOP_MOVES_IT: &str = "the desktop moves windows here (KDE: Meta+Shift+→)";
/// How long the status row names the display a move went to.
pub const SAID_FOR: Duration = Duration::from_secs(3);

/// A display as winit lists it (`MonitorHandle`): its name (none where the platform gives none),
/// its size and origin in physical pixels, and its scale factor (a whole number on Wayland,
/// `wayland/output.rs:87-90`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Monitor {
    pub name: Option<String>,
    pub size: [u32; 2],
    pub position: [i32; 2],
    pub scale: f64,
    /// Its size in points as a window full screen on it measured it ([`Rooms`]) — where that is
    /// not its listed one: Wayland lists a mode's pixels and a whole-number scale
    /// (`wayland/output.rs:48-58`, `:87-90`), so an output at 150 % says too little room.
    pub measured: Option<(f64, f64)>,
}

impl Monitor {
    /// Its scale, 1 where the platform says one that cannot divide (0, not a number).
    fn factor(&self) -> f64 {
        match self.scale {
            s if s.is_finite() && s > 0.0 => s,
            _ => 1.0,
        }
    }

    /// Its top-left corner in logical points: winit's origin divided by the display's own scale.
    /// On macOS and Wayland that is the logical origin (winit's is it times that scale,
    /// `macos/monitor.rs:242-249`, `wayland/output.rs:61-75`); on X11, whose origins are pixels of
    /// one space for every display, it is only a step of the conversion [`Monitor::physical`] undoes.
    pub fn origin(&self) -> (f64, f64) {
        let s = self.factor();
        (
            f64::from(self.position[0]) / s,
            f64::from(self.position[1]) / s,
        )
    }

    /// Its size in logical points: as measured where it was ([`Monitor::measured`]), else as
    /// listed ([`Monitor::listed_room`]).
    pub fn room(&self) -> (f64, f64) {
        self.measured.unwrap_or_else(|| self.listed_room())
    }

    /// Its size in logical points as winit lists it: its pixels over its scale.
    pub fn listed_room(&self) -> (f64, f64) {
        let s = self.factor();
        (f64::from(self.size[0]) / s, f64::from(self.size[1]) / s)
    }

    /// What it is, whatever its place in a list (which shifts as displays come and go): its name,
    /// origin and size as listed — the key of its span viewport ([`Viewport::id`]) and of what was
    /// measured of it ([`Rooms`]).
    pub fn key(&self) -> egui::Id {
        egui::Id::unique(("sopen-display", &self.name, self.position, self.size))
    }

    /// The physical pixel of the logical point `at` on this display (X11 places windows by
    /// physical pixels, one space for every display).
    pub fn physical(&self, at: (f64, f64)) -> (i32, i32) {
        let (origin, s) = (self.origin(), self.factor());
        let off = |v: f64, o: f64| ((v - o) * s).round() as i32;
        (
            self.position[0] + off(at.0, origin.0),
            self.position[1] + off(at.1, origin.1),
        )
    }
}

impl Monitor {
    /// Its area in `space`: from its origin, its size — logical points ([`Monitor::origin`],
    /// [`Monitor::room`]) or X11's pixels as winit gives them.
    pub fn area(&self, space: Space) -> Rect {
        let ((x, y), (w, h)) = match space {
            Space::Logical => (self.origin(), self.room()),
            Space::Physical => (
                (f64::from(self.position[0]), f64::from(self.position[1])),
                (f64::from(self.size[0]), f64::from(self.size[1])),
            ),
        };
        let at = egui::pos2(x as f32, y as f32);
        Rect::from_min_size(at, egui::vec2(w as f32, h as f32))
    }

    /// Its own points (a window's on it) per unit of `space`: one in logical points; on X11 one
    /// over its scale.
    fn points_per_unit(&self, space: Space) -> f32 {
        match space {
            Space::Logical => 1.0,
            Space::Physical => (1.0 / self.factor()) as f32,
        }
    }
}

/// The displays of a pass, in order, and the window's.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Displays {
    /// In display order ([`listed`]).
    pub list: Vec<Monitor>,
    /// The one the window is on: its `current_monitor()` found in the list — none where winit
    /// says none, or names one it does not list.
    pub current: Option<usize>,
    /// Whether the platform lets a window be placed: not Wayland, which has no window position
    /// (`wayland/window/mod.rs:263-275`).
    pub placeable: bool,
    /// The space the list was ordered in, which a span is laid out in ([`span`]).
    pub space: Space,
}

/// The space displays' origins are compared in ([`listed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Space {
    /// Logical points: winit's origin divided by the display's own scale ([`Monitor::origin`]) —
    /// macOS (CoreGraphics' points times the display's scale) and Wayland (the compositor's logical
    /// position times its whole-number scale).
    #[default]
    Logical,
    /// winit's origin as it is: X11's, the CRTC's pixel in one space for every display
    /// (`x11/monitor.rs:173-175`), its scale each CRTC's own (`x11/util/randr.rs:142-152`) — divided,
    /// a ×2.5 display at 3840 would sort before a ×1 one at 1920.
    Physical,
}

/// The space of the platform's origins: macOS's and Wayland's (no window position there) are
/// logical, every other's — X11's — one space of pixels.
pub fn space(macos: bool, placeable: bool) -> Space {
    match macos || !placeable {
        true => Space::Logical,
        false => Space::Physical,
    }
}

/// `monitors` — winit's handles, each with what it says — in display order: by origin in `space`,
/// left to right, then top to bottom (equal origins as winit gave them). The handles in that
/// order, and the list with `current` (the window's monitor) found by its handle.
pub fn listed<H: PartialEq>(
    mut monitors: Vec<(H, Monitor)>,
    current: Option<&H>,
    placeable: bool,
    space: Space,
) -> (Vec<H>, Displays) {
    let at = |m: &Monitor| match space {
        Space::Logical => m.origin(),
        Space::Physical => (f64::from(m.position[0]), f64::from(m.position[1])),
    };
    monitors.sort_by(|(_, a), (_, b)| {
        let (a, b) = (at(a), at(b));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    let current = current.and_then(|c| monitors.iter().position(|(h, _)| h == c));
    let (handles, list) = monitors.into_iter().unzip();
    let displays = Displays {
        list,
        current,
        placeable,
        space,
    };
    (handles, displays)
}

/// The display `by` (1 the next, -1 the previous) from `current` among `n`, around the ends —
/// from none known, the first or the last; none among none.
pub fn step(n: usize, current: Option<usize>, by: i8) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match (current.filter(|&c| c < n), by > 0) {
        (Some(c), true) => (c + 1) % n,
        (Some(c), false) => (c + n - 1) % n,
        (None, true) => 0,
        (None, false) => n - 1,
    })
}

/// The status row's words for display `at` (0-based) of `n`: `display 2/3 — <name> 3840×2160
/// ×1.5` — its physical size, winit's scale, `?` for a display without a name.
pub fn line(at: usize, n: usize, m: &Monitor) -> String {
    let name = (m.name.as_deref())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("?");
    let (w, h) = (m.size[0], m.size[1]);
    format!(
        "display {}/{n} — {name} {w}×{h} ×{}",
        at + 1,
        scale_text(m.scale)
    )
}

/// A scale as the status row says it: `1.5`, `2`, `1.25` (two decimals at most).
fn scale_text(scale: f64) -> String {
    let text = format!("{scale:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Where a window goes on a display: its frame's top-left corner, in logical points, and the size
/// its content is asked for where it is shrunk (none: its size kept).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub at: (f64, f64),
    pub inner: Option<(f64, f64)>,
}

/// The window — `outer` its frame, `inner` its content, in logical points — centred on `on`: its
/// size kept where it fits the display, else shrunk to fit it, each side on its own, the content by
/// as much as the frame (winit gives no work area, `monitor.rs:112-164`: the display's whole size
/// is the room). A display that says no size keeps the window's, at its corner.
pub fn centred(outer: (f64, f64), inner: (f64, f64), on: &Monitor) -> Placed {
    let (origin, room) = (on.origin(), on.room());
    if room.0 < 1.0 || room.1 < 1.0 {
        let inner = None;
        return Placed { at: origin, inner };
    }
    let frame = (outer.0.min(room.0), outer.1.min(room.1));
    let at = (
        origin.0 + (room.0 - frame.0) / 2.0,
        origin.1 + (room.1 - frame.1) / 2.0,
    );
    let edges = ((outer.0 - inner.0).max(0.0), (outer.1 - inner.1).max(0.0));
    let shrunk = || ((frame.0 - edges.0).max(1.0), (frame.1 - edges.1).max(1.0));
    let inner = (frame != outer).then(shrunk);
    Placed { at, inner }
}

/// A move a window's pass asked for: to display `to` of its list of `of`, as listed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Move {
    pub to: usize,
    pub of: usize,
    pub monitor: Monitor,
}

/// What the shell does for a move (17 §4), by whether the window is full screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Full screen goes to display `to`: on macOS left, the window moved there, entered again;
    /// elsewhere borderless on that monitor (on Wayland the compositor is given the output).
    FullScreen { to: usize },
    /// The window goes to display `to`, `placed` so ([`centred`]).
    Window { to: usize, placed: Placed },
}

/// [`Plan`] of `asked` for a window full screen or not, `outer` its frame and `inner` its content
/// (logical points).
pub fn plan(asked: &Move, full: bool, outer: (f64, f64), inner: (f64, f64)) -> Plan {
    let to = asked.to;
    match full {
        true => Plan::FullScreen { to },
        false => Plan::Window {
            to,
            placed: centred(outer, inner, &asked.monitor),
        },
    }
}

/// What carries a move out ([`apply`]): the shell's is winit's (`gui::Winit`), the test kit's
/// records what it is asked.
pub trait Mover {
    /// The window's frame and its content, in logical points.
    fn frame(&self) -> Frame;
    /// Full screen to display `to` of the list, `on` as listed.
    fn hop(&mut self, to: usize, on: &Monitor);
    /// The window placed so on display `to`, `on` as listed.
    fn place(&mut self, to: usize, on: &Monitor, placed: Placed);
}

/// A move asked for, carried out: planned for the window full screen or not ([`plan`], the
/// window's frame as `mover` says) and done by `mover` as planned — the one place the shell and the
/// test kit both go through. The plan.
pub fn apply(mover: &mut impl Mover, asked: &Move, full: bool) -> Plan {
    let (outer, inner) = mover.frame();
    let planned = plan(asked, full, outer, inner);
    match &planned {
        Plan::FullScreen { to } => mover.hop(*to, &asked.monitor),
        Plan::Window { to, placed } => mover.place(*to, &asked.monitor, *placed),
    }
    planned
}

/// What carries a pass's full screen and its move out ([`carry`]): the shell's is winit's
/// (`gui::Winit`), the test kit's records what it is asked — so the kit drives the sequence the
/// shell runs.
pub trait Screen: Mover {
    /// Whether full screen can be entered (`entering`) or left now: not entered while the shell's
    /// window is known to be off screen (it asks to be called again soon).
    fn may(&mut self, entering: bool) -> bool;
    /// Full screen on the window's display (`Some`), or left (`None`), as the platform does it.
    fn full_screen(&mut self, full: Option<super::Display>);
    /// The display the window is on now (its `current_monitor()`), as winit says it.
    fn home(&self) -> Option<Monitor>;
    /// The window put back at `frame`, centred on `home` ([`rehome`]).
    fn rehome(&mut self, home: &Monitor, frame: Frame);
    /// A move carried out as `planned` (the shell logs it).
    fn moved(&mut self, asked: &Move, planned: &Plan);
    /// After a move: full screen is off though it was on — an enter refused where the window has
    /// a screen to fill; the next pass enters again.
    fn refused(&self) -> bool;
    /// Whether a window can be placed (not Wayland), and whether this is macOS.
    fn platform(&self) -> (bool, bool);
}

/// A pass's full screen and move carried out (08 §4a, 17 §4), the shell's and the test kit's
/// alike: `was` the full screen applied before, `full` the one the pass ends with, `moving` the
/// move it asked for, `closing` whether a close went through it. Entering keeps the window's frame
/// ([`Hops::entered`]); leaving puts it back where [`Hops::left`] says — the display it is on read
/// before it leaves — but not as it closes. Going between the window's display and the span
/// (`Display::Current`, `Display::Span`) is no change of full screen. Then the move, none as the
/// window closes: planned and done ([`apply`]) and remembered ([`Hops::moved`]). The full screen
/// applied.
pub fn carry(
    screen: &mut impl Screen,
    hops: &mut Hops,
    was: Option<super::Display>,
    full: Option<super::Display>,
    moving: Option<&Move>,
    closing: bool,
) -> Option<super::Display> {
    let entering = full.is_some();
    let mut now = was;
    if entering == was.is_some() {
        now = full;
    } else if screen.may(entering) {
        if entering {
            hops.entered(screen.frame());
        }
        let (placeable, macos) = screen.platform();
        let back = match entering {
            true => None,
            false => hops.left(placeable, macos).filter(|_| !closing),
        };
        let home = back.and_then(|_| screen.home());
        screen.full_screen(full);
        if let (Some(frame), Some(home)) = (back, home) {
            screen.rehome(&home, frame);
        }
        now = full;
    }
    if let Some(asked) = moving.filter(|_| !closing) {
        let planned = apply(screen, asked, now.is_some());
        hops.moved(&planned);
        screen.moved(asked, &planned);
        if now.is_some() && screen.refused() {
            now = None;
        }
    }
    now
}

/// Whether leaving a full screen puts the window back, centred, on the display it is on: only
/// after the full screen was moved (`hopped`), where a window can be placed and not on macOS.
/// X11: a move asks winit for borderless full screen on the other monitor while full, and winit
/// keeps the full frame's corner, on the display left, as where leaving puts the window
/// (`x11/window.rs:802-803`, `:741-748`). macOS left and entered again for the move, keeping the
/// window's frame on the new display; Wayland has no window position, its compositor places it.
pub fn rehome(hopped: bool, placeable: bool, macos: bool) -> bool {
    hopped && placeable && !macos
}

/// A window's frame and its content, in logical points.
pub type Frame = ((f64, f64), (f64, f64));

/// What is kept of a full screen across moves (17 §4), the shell's and the test kit's alike: whether
/// it was moved to another display and the window's frame as it was entered — where leaving it puts
/// the window back ([`rehome`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hops {
    hopped: bool,
    windowed: Option<Frame>,
}

impl Hops {
    /// Full screen entered, the window's `frame` as it is.
    pub fn entered(&mut self, frame: Frame) {
        *self = Hops {
            hopped: false,
            windowed: Some(frame),
        };
    }

    /// A move carried out as `planned`: full screen moved is remembered.
    pub fn moved(&mut self, planned: &Plan) {
        if matches!(planned, Plan::FullScreen { .. }) {
            self.hopped = true;
        }
    }

    /// Full screen left: the frame the window is put back at, centred on the display it is on, where
    /// [`rehome`] says so (the frame as entered: winit's sizes right after leaving may still be the
    /// full frame's) — else none. Forgets the move either way (entering again forgets it too).
    pub fn left(&mut self, placeable: bool, macos: bool) -> Option<Frame> {
        let back = rehome(self.hopped, placeable, macos).then_some(self.windowed);
        self.hopped = false;
        back.flatten()
    }
}

/// The displays kept in a pass's context ([`set`]).
#[derive(Clone, Default)]
struct Kept(Displays);

fn kept_id() -> egui::Id {
    egui::Id::unique("sopen-displays")
}

/// Says the displays `ctx`'s pass may move its window between (the shell before the window's
/// pass, the test kit a fake list), or none (`None`, after it).
pub fn set(ctx: &egui::Context, displays: Option<Displays>) {
    ctx.data_mut(|d| match displays {
        Some(displays) => {
            d.insert_temp(kept_id(), Kept(displays));
        }
        None => d.remove::<Kept>(kept_id()),
    });
}

/// The displays of `ctx`'s pass: none in a pass the shell read none for, and in a terminal.
pub fn of(ctx: &egui::Context) -> Option<Displays> {
    ctx.data(|d| d.get_temp::<Kept>(kept_id()))
        .map(|Kept(displays)| displays)
}

/// Whether the shell reads the displays for this pass: a display key (`N`, or `F` for
/// `Shift+F`'s span, any modifiers) pressed in its input. A scripted run's keys are played inside
/// the window's pass (`SOPEN_KEYS`), after this is asked: the shell reads them for every pass of
/// one — and for every pass of a span, which follows the list as it changes.
pub fn wanted(ctx: &egui::Context) -> bool {
    ctx.input(|i| wanted_in(&i.events))
}

/// [`wanted`] of a pass's input `events`.
pub fn wanted_in(events: &[egui::Event]) -> bool {
    (events.iter()).any(|e| {
        matches!(
            e,
            egui::Event::Key {
                key: Key::N | Key::F,
                pressed: true,
                ..
            }
        )
    })
}

/// Whether the shell reads the displays for a pass — the shell's rule and the test kit's: for
/// every pass of a run whose keys are played inside the window's pass (`every_pass`), of a span
/// (the full screen applied, `applied`: the span follows the list as it changes), and where the
/// pass's input holds a display key ([`wanted_in`]).
pub fn reads(every_pass: bool, applied: Option<super::Display>, events: &[egui::Event]) -> bool {
    every_pass || applied == Some(super::Display::Span) || wanted_in(events)
}

/// The move a pass asked for ([`keys`]).
#[derive(Clone, Default)]
struct Asked(Move);

fn asked_id() -> egui::Id {
    egui::Id::unique("sopen-display-move")
}

/// The move this pass asked for, taken: the shell's and the test kit's, after the window's pass.
pub fn take_move(ctx: &egui::Context) -> Option<Move> {
    ctx.data_mut(|d| d.remove_temp::<Asked>(asked_id()))
        .map(|Asked(asked)| asked)
}

/// The line a move said on the status row, and until when (egui's clock, in seconds).
#[derive(Clone, Default)]
struct Said {
    text: String,
    until: f64,
}

fn said_id() -> egui::Id {
    egui::Id::unique("sopen-display-said")
}

/// `N` / `Shift+N` in an image or media window's pass, `full` its full screen (17 §4): exactly
/// these keys, a held one once; none in a terminal or in a pass without a list ([`of`]). What the
/// status row says: [`ONE_DISPLAY`], [`THE_DESKTOP_MOVES_IT`], or the display a move is asked to
/// ([`line`], said for [`SAID_FOR`]: [`expire`]); an empty list says nothing.
pub fn keys(ctx: &egui::Context, full: bool) -> Option<Status> {
    keys_with(ctx, full, false)
}

/// [`keys`] in a window that may span (`spanning`): while it does, there is no other display to
/// go to — [`SPANNING`], nothing moved.
pub fn keys_with(ctx: &egui::Context, full: bool, spanning: bool) -> Option<Status> {
    if super::in_terminal(ctx) {
        return None;
    }
    let by = match () {
        _ if super::zoom::pressed_once(ctx, Key::N, Modifiers::NONE) => 1,
        _ if super::zoom::pressed_once(ctx, Key::N, Modifiers::SHIFT) => -1,
        _ => return None,
    };
    if spanning {
        return Some(Status::info(SPANNING));
    }
    let displays = of(ctx)?;
    let n = displays.list.len();
    if n == 1 {
        return Some(Status::info(ONE_DISPLAY));
    }
    if !full && !displays.placeable {
        return Some(Status::info(THE_DESKTOP_MOVES_IT));
    }
    let to = step(n, displays.current, by)?;
    let monitor = displays.list.get(to)?.clone();
    let text = line(to, n, &monitor);
    ctx.data_mut(|d| d.insert_temp(asked_id(), Asked(Move { to, of: n, monitor })));
    Some(say(ctx, text))
}

/// `text` on the status row for [`SAID_FOR`] ([`expire`]).
fn say(ctx: &egui::Context, text: String) -> Status {
    let until = ctx.input(|i| i.time) + SAID_FOR.as_secs_f64();
    let said = Said {
        text: text.clone(),
        until,
    };
    ctx.data_mut(|d| d.insert_temp(said_id(), said));
    ctx.request_repaint_after(SAID_FOR);
    Status::info(text)
}

/// `status` once a move's line in it has been said for [`SAID_FOR`]: cleared — a line said since
/// stays. Until then a repaint is asked for at its end, so it goes without input.
pub fn expire(ctx: &egui::Context, status: &mut Status) {
    let Some(said) = ctx.data(|d| d.get_temp::<Said>(said_id())) else {
        return;
    };
    let now = ctx.input(|i| i.time);
    let forget = || ctx.data_mut(|d| d.remove_temp::<Said>(said_id()));
    if status.text != said.text {
        forget();
    } else if now >= said.until {
        *status = Status::default();
        forget();
    } else {
        ctx.request_repaint_after(Duration::from_secs_f64(said.until - now));
    }
}

/// The keys' line of the key help (F1) in the image and media windows: one text in both backends
/// (T27), saying they are the window's.
pub fn key_line() -> (String, String) {
    (
        "N · Shift+N".to_string(),
        "The window, or its full screen, to the next · previous display (in the window)"
            .to_string(),
    )
}

/// `Shift+F`'s line of the key help (F1) where the picture has full screen: one text in both
/// backends (T27), saying it is the window's.
pub fn span_line() -> (String, String) {
    (
        "Shift+F".to_string(),
        "Span: full screen over every display (Shift+F or Esc back; in the window)".to_string(),
    )
}

/// The part of the picture a display shows in a span: in the picture's units (its shape, as it
/// is drawn), as a fraction of the picture (the texture's coordinates), and where it is drawn in
/// the display's viewport, in its points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub source: Rect,
    pub uv: Rect,
    pub dest: Rect,
}

/// A display's slice of a span (17 §4).
#[derive(Debug, Clone, PartialEq)]
pub struct Slice {
    /// The display, its place in the list.
    pub display: usize,
    /// Its area in the list's space ([`Monitor::area`]).
    pub area: Rect,
    /// Its viewport's size in its own points: its area's, on X11 over its scale.
    pub size: Vec2,
    /// The whole picture in the viewport's points — past its edges where it goes on over the
    /// other displays.
    pub picture: Rect,
    /// What of the picture it shows — none where the picture does not reach it (a display beside
    /// a contained picture's black, one off the box's middle).
    pub part: Option<Part>,
}

/// A picture of `shape` spanning the displays of a list (17 §4): their bounding box in the list's
/// space, the picture contained in it, centred, and each display's slice.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub bounds: Rect,
    pub picture: Rect,
    pub slices: Vec<Slice>,
}

/// A picture of `shape` over `displays` (17 §4): laid out in the space the list was ordered in
/// ([`Space`]: logical points on macOS and Wayland, X11's pixels) — the displays' bounding box (a
/// display without a size left out of it), the picture contained in it (`zoom::fit_scale`, the
/// whole picture), and each display's slice in its own points. A gap between displays keeps its
/// share of the picture, unseen, as a bezel does. None with fewer than two displays, or a box
/// without an area.
pub fn span(displays: &Displays, shape: Vec2) -> Option<Span> {
    if displays.list.len() < 2 {
        return None;
    }
    let space = displays.space;
    let areas: Vec<Rect> = (displays.list.iter()).map(|m| m.area(space)).collect();
    let sized = areas.iter().filter(|a| a.is_positive());
    let bounds = sized.fold(Rect::NOTHING, |b, a| b.union(*a));
    if !bounds.is_positive() {
        return None;
    }
    let fit = super::zoom::fit_scale(bounds.size(), shape, false);
    let picture = Rect::from_center_size(bounds.center(), shape * fit);
    let slices = (displays.list.iter().zip(areas).enumerate())
        .map(|(display, (monitor, area))| {
            let unit = monitor.points_per_unit(space);
            let local = |r: Rect| {
                Rect::from_min_size(((r.min - area.min) * unit).to_pos2(), r.size() * unit)
            };
            let shown = picture.intersect(area);
            let part = shown.is_positive().then(|| {
                let (from, to) = (shown.min - picture.min, shown.max - picture.min);
                Part {
                    source: Rect::from_min_max((from / fit).to_pos2(), (to / fit).to_pos2()),
                    uv: Rect::from_min_max(
                        (from / picture.size()).to_pos2(),
                        (to / picture.size()).to_pos2(),
                    ),
                    dest: local(shown),
                }
            });
            Slice {
                display,
                area,
                size: area.size() * unit,
                picture: local(picture),
                part,
            }
        })
        .collect();
    Some(Span {
        bounds,
        picture,
        slices,
    })
}

/// The status row's words as a span starts (17 §4): `span: 3 displays — 7680×2160`, the
/// displays' box in the list's space (points on macOS and Wayland, pixels on X11).
pub fn span_words(span: &Span) -> String {
    let (n, size) = (span.slices.len(), span.bounds.size());
    format!("span: {n} displays — {:.0}×{:.0}", size.x, size.y)
}

/// What `Shift+F` asks of a picture's window ([`span_key`]).
#[derive(Debug, Clone)]
pub enum SpanKey {
    /// Span on — full screen over every display — and the status row's words, said for
    /// [`SAID_FOR`] ([`span_words`]).
    On(Status),
    /// Span off: full screen on the display the window is on.
    Off,
    /// Nothing to span: the status row's words ([`ONE_DISPLAY`]).
    Said(Status),
}

/// `Shift+F` in an image or media window's pass (17 §4), `spanning` whether it spans: exactly
/// that key, a held one once. Spanning, it leaves the span; else, with two displays or more in the
/// pass's list, it spans them — with one it says [`ONE_DISPLAY`]. None in a terminal (the window's
/// key), in a pass without a list ([`of`]), with an empty one.
pub fn span_key(ctx: &egui::Context, spanning: bool) -> Option<SpanKey> {
    if super::in_terminal(ctx) || !super::zoom::pressed_once(ctx, Key::F, Modifiers::SHIFT) {
        return None;
    }
    if spanning {
        return Some(SpanKey::Off);
    }
    let displays = of(ctx)?;
    match displays.list.len() {
        0 => None,
        1 => Some(SpanKey::Said(Status::info(ONE_DISPLAY))),
        _ => {
            let words = span_words(&span(&displays, Vec2::splat(1.0))?);
            Some(SpanKey::On(say(ctx, words)))
        }
    }
}

/// Whether a span goes on in this pass: not where the pass's list has fewer than two displays
/// left (one unplugged under it) — a pass without a list says nothing new.
pub fn span_holds(ctx: &egui::Context) -> bool {
    of(ctx).is_none_or(|d| d.list.len() >= 2)
}

/// The picture a spanning window draws, kept for the shell after the window's pass.
#[derive(Clone, Copy, Default)]
struct Drawn {
    tex: TextureId,
    shape: Vec2,
}

fn drawn_id() -> egui::Id {
    egui::Id::unique("sopen-span-picture")
}

/// A spanning window's picture — `tex`, drawn at its `shape` — kept for the shell, which draws
/// the other displays' slices of it after the window's pass ([`take_picture`]). Where the window
/// draws it, in its own points: the whole picture of its own display's slice ([`span`]), past the
/// window's edges where it goes on over the others — or none in a pass with no span to lay out
/// (no list, the window's display not in it).
pub fn spanned(ctx: &egui::Context, tex: TextureId, shape: Vec2) -> Option<Rect> {
    ctx.data_mut(|d| d.insert_temp(drawn_id(), Drawn { tex, shape }));
    let displays = of(ctx)?;
    let current = displays.current?;
    let span = span(&displays, shape)?;
    span.slices.into_iter().nth(current).map(|s| s.picture)
}

/// The picture this pass's window spans ([`spanned`]), taken: the shell's and the test kit's,
/// after the window's pass.
pub fn take_picture(ctx: &egui::Context) -> Option<(TextureId, Vec2)> {
    ctx.data_mut(|d| d.remove_temp::<Drawn>(drawn_id()))
        .map(|drawn| (drawn.tex, drawn.shape))
}

/// Where a span's viewport goes on its display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// macOS: a borderless window over the display — its corner and size, in points (one window
    /// cannot cover two displays there; a native full screen would be a Space of its own,
    /// winit's `toggleFullScreen`, `macos/window_delegate.rs:1418`).
    Over { at: Pos2, size: Vec2 },
    /// Elsewhere: borderless full screen on the display, its place in the list (X11 moves the
    /// window there and fills it; Wayland gives the compositor the output).
    Full(usize),
}

/// A viewport a span asks for (17 §4): on a display other than the window's, its slice of the
/// picture, `tex` (none: the window gave none this pass — black).
#[derive(Debug, Clone, PartialEq)]
pub struct Viewport {
    /// Its egui viewport: the display's own ([`Monitor::key`]), not its place in the list — a
    /// display unplugged or plugged in shifts the places, never another display's viewport.
    pub id: egui::ViewportId,
    pub monitor: Monitor,
    pub place: Place,
    pub slice: Slice,
    pub tex: Option<TextureId>,
}

/// The viewports a pass ends with (17 §4), the shell's and the test kit's alike: one per display
/// but the window's — which draws its own slice — while the span is the full screen applied
/// (`full`: none in the pass a close goes through, [`carry`] of `full_screen_after`'s), the
/// picture the window gave (`picture`, [`take_picture`]) over the pass's list. None in a run that
/// does not touch the screen (`acting` false: a scripted one, but under `SOPEN_FULLSCREEN_LOG`),
/// with fewer than two displays, or with the window's display not in the list. Each placed as the
/// platform can ([`Place`]; `macos`). The viewports a pass does not ask for are gone after it
/// (egui keeps only the children a pass showed, `context.rs:3260-3270`).
pub fn viewports(
    full: Option<super::Display>,
    displays: Option<&Displays>,
    picture: Option<(TextureId, Vec2)>,
    acting: bool,
    macos: bool,
) -> Vec<Viewport> {
    let asked = full == Some(super::Display::Span) && acting;
    let Some(displays) = displays.filter(|_| asked) else {
        return vec![];
    };
    let Some(current) = displays.current else {
        return vec![];
    };
    let shape = picture.map_or(Vec2::splat(1.0), |(_, shape)| shape);
    let Some(span) = span(displays, shape) else {
        return vec![];
    };
    (span.slices.into_iter().zip(&displays.list))
        .filter(|(slice, _)| slice.display != current)
        .map(|(slice, monitor)| Viewport {
            id: egui::ViewportId(monitor.key()),
            monitor: monitor.clone(),
            place: match macos {
                true => Place::Over {
                    at: slice.area.min,
                    size: slice.size,
                },
                false => Place::Full(slice.display),
            },
            slice: Slice {
                part: slice.part.filter(|_| picture.is_some()),
                ..slice
            },
            tex: picture.map(|(tex, _)| tex),
        })
        .collect()
}

/// What of a span viewport's input reaches the window's next pass (17 §4: input from any
/// display): its keys, pressed and let go, and typed text — `Shift+F` and Esc there leave the
/// span, and every other key acts as in the window. Its pointer stays there: the picture is not
/// moved or zoomed in a span.
pub fn forwarded(events: &[egui::Event]) -> Vec<egui::Event> {
    let keys = events
        .iter()
        .filter(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
    keys.cloned().collect()
}

/// The keys typed in a span's viewports ([`forwarded`]) put into the window's next input
/// `events`, after its own — none in a scripted run, whose input is ignored (the shell's raw input
/// hook and the test kit's alike).
pub fn with_span_keys(events: &mut Vec<egui::Event>, keys: Vec<egui::Event>, scripted: bool) {
    if !scripted {
        events.extend(keys);
    }
}

/// The span's viewports full screen on a display by its place in winit's list (`now`: each its
/// id and that place) that are put there once more (`SetMonitor`): a viewport new since the last
/// pass (`before`), or one whose display's place changed — a display unplugged or plugged in
/// before it. egui sends `SetMonitor` itself only when a viewport's builder's index changes
/// (`viewport.rs:955-959`), and creation reads the event loop's list (`egui-winit lib.rs:2225`),
/// not the window's (`:2067`).
pub fn retargets(
    before: &[(egui::ViewportId, usize)],
    now: &[(egui::ViewportId, usize)],
) -> Vec<egui::ViewportId> {
    (now.iter())
        .filter(|placed| !before.contains(placed))
        .map(|&(id, _)| id)
        .collect()
}

/// What a span's viewport is made with: undecorated, not made active (the window keeps the
/// keyboard) — over its display's points on macOS ([`Place::Over`]), elsewhere full screen on
/// winit's monitor `at` (its place in winit's own list, egui's index); none where that is not
/// known (the display gone from winit's list).
pub fn builder(viewport: &Viewport, at: Option<usize>) -> Option<egui::ViewportBuilder> {
    let builder = egui::ViewportBuilder::default()
        .with_title("xtools — span")
        .with_decorations(false)
        .with_active(false);
    match viewport.place {
        Place::Over { at, size } => Some(builder.with_position(at).with_inner_size(size)),
        Place::Full(_) => at.map(|at| builder.with_monitor(at)),
    }
}

/// What full-screen windows measured of their displays (17 §4), by display ([`Monitor::key`]):
/// its room in points, where the list is in points (macOS, Wayland) — Wayland's listed room is a
/// mode's pixels over a whole-number scale. Kept by the shell and the test kit across passes,
/// given to each pass's list ([`Rooms::apply`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rooms(std::collections::HashMap<egui::Id, (f64, f64)>);

impl Rooms {
    /// A window on `monitor` — full screen as winit says it (`full`: egui's `ViewportInfo`), its
    /// inside `size` points — measuring it: kept where the list's `space` is points and the
    /// window is full screen (macOS's simple full screen is not winit's: never measured there).
    /// The room kept and the one listed where it changed what was kept (a pass whose list then
    /// differs lays the span out again), else none.
    pub fn measure(
        &mut self,
        monitor: &Monitor,
        space: Space,
        full: Option<bool>,
        size: Option<Vec2>,
    ) -> Option<((f64, f64), (f64, f64))> {
        let size = size.filter(|s| s.x >= 1.0 && s.y >= 1.0);
        let (Some(size), Some(true), Space::Logical) = (size, full, space) else {
            return None;
        };
        let room = (f64::from(size.x), f64::from(size.y));
        let before = self.0.insert(monitor.key(), room);
        (before != Some(room)).then(|| (room, monitor.listed_room()))
    }

    /// `displays` with each display's room as measured, where it was; what was measured of a
    /// display the list no longer has is forgotten (one plugged in again, or at another
    /// resolution — another key — is laid out as listed until it is measured again).
    pub fn apply(&mut self, mut displays: Displays) -> Displays {
        let keys: Vec<egui::Id> = displays.list.iter().map(Monitor::key).collect();
        self.0.retain(|key, _| keys.contains(key));
        for monitor in &mut displays.list {
            monitor.measured = self.0.get(&monitor.key()).copied();
        }
        displays
    }
}

/// What a window's pass says of its display ([`Rooms::measure`]): whether winit says the window
/// is full screen (egui's `ViewportInfo`) and the size of the pass's screen in points — the screen
/// rect egui-winit gives from the window's inner size alone (`egui-winit lib.rs:328-334`), not
/// `ViewportInfo::inner_rect`, which needs the window's position (`lib.rs:1430-1431`) and is
/// never there on Wayland (winit's `inner_position` is always an error there,
/// `wayland/window/mod.rs:268-270`) — the one place measuring is for.
pub fn reported(input: &egui::InputState) -> (Option<bool>, Option<Vec2>) {
    let size = Some(input.viewport_rect().size());
    (input.viewport().fullscreen, size)
}

/// The span's viewports full screen on a display, each with its display's place in winit's list
/// (`place_of` its place in the list; none: not in winit's) — asked only for those: winit's list
/// is read only where a viewport needs it, never for macOS's (placed over their displays' points)
/// nor in a pass without a span.
pub fn placed(
    viewports: &[Viewport],
    mut place_of: impl FnMut(usize) -> Option<usize>,
) -> Vec<(egui::ViewportId, usize)> {
    (viewports.iter())
        .filter_map(|v| match v.place {
            Place::Full(k) => place_of(k).map(|at| (v.id, at)),
            Place::Over { .. } => None,
        })
        .collect()
}

/// The log's line for a measured room ([`Rooms::measure`]) that differs from the listed one by
/// more than a point: `span: display 2/3 measured 2560x1440, listed 1920x1080`.
pub fn measured_words(
    at: usize,
    of: usize,
    measured: (f64, f64),
    listed: (f64, f64),
) -> Option<String> {
    let off = (measured.0 - listed.0)
        .abs()
        .max((measured.1 - listed.1).abs());
    (off > 1.0).then(|| {
        format!(
            "span: display {}/{of} measured {:.0}x{:.0}, listed {:.0}x{:.0}",
            at + 1,
            measured.0,
            measured.1,
            listed.0,
            listed.1
        )
    })
}

#[cfg(test)]
pub(crate) mod tests;
