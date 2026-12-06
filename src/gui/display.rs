//! Displays (17 §4, PL-display): `N` / `Shift+N` move the window, or its full screen, to the next
//! / previous display, in the image and media windows.
//!
//! - **The list** ([`Displays`]): winit's monitors, read by the shell for a pass that may want them
//!   ([`wanted`]) and ordered by their origin — left to right, then top to bottom, not winit's
//!   order ([`listed`]), in the platform's own space ([`Space`]: logical points on macOS and
//!   Wayland, X11's one space of pixels) — with the one the window is on (its `current_monitor()`)
//!   and whether the platform lets a window be placed at all (Wayland does not). Kept in the pass's
//!   context ([`set`], [`of`]), as a terminal keeps its screen (`term::screen::of`), for that pass
//!   only; the test kit puts fake lists there. A terminal's context has none.
//! - **The keys** ([`keys`]): exactly `N` and `Shift+N`, a held key once; nothing in a terminal
//!   (window-only: [`key_line`] says so) or in a pass without a list. One display says
//!   [`ONE_DISPLAY`]; on Wayland a window not full screen says [`THE_DESKTOP_MOVES_IT`]; else the
//!   next / previous display, around the ends ([`step`]), is asked for ([`Move`]) and named on the
//!   status row ([`line`]) for [`SAID_FOR`] ([`expire`]).
//! - **The move** ([`apply`], one seam for the shell and the test kit): planned ([`plan`]) and done
//!   by a [`Mover`] — the shell's is winit's (`gui::apply_move`, after the window's pass, where it
//!   applies full screen, logged by `SOPEN_FULLSCREEN_LOG`), the test kit's records. Full screen goes
//!   to that display, or the window is centred on it, its size kept where it fits, else shrunk to
//!   fit ([`centred`]; winit gives no work area). Nothing remembers the target: full screen is still
//!   asked on the display the window is on (`Display::Current`), so a display unplugged under it
//!   leaves nothing pointing at it. A full screen moved so and then left on X11 has the window put
//!   back on the display it was on ([`rehome`]): winit would put it at the corner of the display
//!   full screen first came from.

use super::Status;
use eframe::egui::{self, Key, Modifiers};
use std::time::Duration;

/// `N` / `Shift+N` with one display.
pub const ONE_DISPLAY: &str = "one display";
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

    /// Its size in logical points.
    pub fn room(&self) -> (f64, f64) {
        let s = self.factor();
        (f64::from(self.size[0]) / s, f64::from(self.size[1]) / s)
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
}

/// The space displays' origins are compared in ([`listed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    /// Logical points: winit's origin divided by the display's own scale ([`Monitor::origin`]) —
    /// macOS (CoreGraphics' points times the display's scale) and Wayland (the compositor's logical
    /// position times its whole-number scale).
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

/// Whether the shell reads the displays for this pass: a display key (`N`, any modifiers) pressed
/// in its input. A scripted run's keys are played inside the window's pass (`SOPEN_KEYS`), after
/// this is asked: the shell reads them for every pass of one.
pub fn wanted(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        (i.events.iter()).any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: Key::N,
                    pressed: true,
                    ..
                }
            )
        })
    })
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
    if super::in_terminal(ctx) {
        return None;
    }
    let by = match () {
        _ if super::zoom::pressed_once(ctx, Key::N, Modifiers::NONE) => 1,
        _ if super::zoom::pressed_once(ctx, Key::N, Modifiers::SHIFT) => -1,
        _ => return None,
    };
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
    let until = ctx.input(|i| i.time) + SAID_FOR.as_secs_f64();
    ctx.data_mut(|d| {
        d.insert_temp(asked_id(), Asked(Move { to, of: n, monitor }));
        let text = text.clone();
        d.insert_temp(said_id(), Said { text, until });
    });
    ctx.request_repaint_after(SAID_FOR);
    Some(Status::info(text))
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

#[cfg(test)]
pub(crate) mod tests;
