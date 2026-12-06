//! A1 (17 §7): the displays as data, against fake monitor lists — their order, the window's, the
//! next and previous around the ends, the status row's words, where a window goes and what the
//! shell is asked to do.

use super::*;

/// A display named `name`, `w`×`h` physical pixels at the physical `x`, `y`, scaled `scale`.
fn monitor(name: &str, (w, h): (u32, u32), (x, y): (i32, i32), scale: f64) -> Monitor {
    Monitor {
        name: Some(name.to_string()),
        size: [w, h],
        position: [x, y],
        scale,
        measured: None,
    }
}

/// Three displays side by side for the windows' tests, listed as winit may list them (the middle
/// one first): Left 1920×1080 ×1 at -1920, Middle 2560×1440 ×1 at 0 — the window's — and Right
/// 3840×2160 ×1.5 at 2560 points (3840 physical); a window can be placed where `placeable`.
pub(crate) fn three(placeable: bool) -> Displays {
    let monitors = vec![
        (2, monitor("Middle", (2560, 1440), (0, 0), 1.0)),
        (3, monitor("Right", (3840, 2160), (3840, 0), 1.5)),
        (1, monitor("Left", (1920, 1080), (-1920, 0), 1.0)),
    ];
    listed(monitors, Some(&2), placeable, Space::Logical).1
}

/// Two 1920×1080 ×1 displays side by side, the window on the left one.
pub(crate) fn two() -> Displays {
    let monitors = vec![
        (2, monitor("Right", (1920, 1080), (1920, 0), 1.0)),
        (1, monitor("Left", (1920, 1080), (0, 0), 1.0)),
    ];
    listed(monitors, Some(&1), true, Space::Logical).1
}

/// Two displays on Wayland (no window position, logical points): a laptop's 3840×2160 output at
/// 150 % — listed with a whole-number scale, 2, so 1920×1080 points, where a window full screen
/// on it measures 2560×1440 — and a 1920×1080 ×1 display right of it at 2560 points, the window's.
pub(crate) fn wayland_at_150() -> Displays {
    let monitors = vec![
        (1, monitor("eDP-1", (3840, 2160), (0, 0), 2.0)),
        (2, monitor("DP-1", (1920, 1080), (2560, 0), 1.0)),
    ];
    listed(monitors, Some(&2), false, Space::Logical).1
}

/// One display, the window's.
pub(crate) fn one() -> Displays {
    let monitors = vec![(1, monitor("Built-in", (3024, 1964), (0, 0), 2.0))];
    listed(monitors, Some(&1), true, Space::Logical).1
}

/// The names of `displays`' list, in order.
fn names(displays: &Displays) -> Vec<&str> {
    (displays.list.iter())
        .map(|m| m.name.as_deref().unwrap_or("?"))
        .collect()
}

/// Four displays as winit may give them (its order is the platform's, not the desk's): a laptop
/// at ×2 left of the middle, the main one, one above the main one, one to its right — handles
/// 10, 11, 12, 13 in that order.
fn desk() -> Vec<(u32, Monitor)> {
    vec![
        (10, monitor("Main", (2560, 1440), (0, 0), 1.0)),
        (11, monitor("Right", (1920, 1080), (2560, 200), 1.0)),
        (12, monitor("Above", (2560, 1440), (0, -1440), 1.0)),
        (13, monitor("Laptop", (3024, 1964), (-3024, 400), 2.0)),
    ]
}

/// A1: the list is in display order — by logical origin, left to right, then top to bottom — not
/// in winit's (Mutation: sorting by nothing, winit's order kept — this test fails).
#[test]
fn a1_the_displays_are_ordered_by_origin_not_winits_order() {
    let (handles, displays) = listed(desk(), Some(&11), true, Space::Logical);
    assert_eq!(names(&displays), ["Laptop", "Above", "Main", "Right"]);
    assert_eq!(handles, [13, 12, 10, 11], "the handles in the same order");
    assert_eq!(
        displays.current,
        Some(3),
        "the window's: Right, by its handle"
    );
    assert!(displays.placeable);
}

/// A1, macOS and Wayland: the order is by logical points — their physical origin is the logical one
/// times the display's own scale: a ×2 display 1000 points left of the main one is at -2000
/// physical, left of a ×1 display at -1500 points, which is right of it on the desk.
#[test]
fn a1_the_order_is_by_logical_points_across_scales() {
    let monitors = vec![
        (1, monitor("Narrow", (1500, 900), (-1500, 0), 1.0)),
        (2, monitor("Retina", (2000, 1800), (-2000, 0), 2.0)),
        (3, monitor("Main", (1920, 1080), (0, 0), 1.0)),
    ];
    let (_, displays) = listed(monitors, None, true, Space::Logical);
    // Logical origins: Narrow -1500, Retina -1000, Main 0.
    assert_eq!(names(&displays), ["Narrow", "Retina", "Main"]);
    assert_eq!(displays.list[1].origin(), (-1000.0, 0.0));
    assert_eq!(displays.list[1].room(), (1000.0, 900.0));
}

/// A1, X11: origins are pixels of one space for every display, each CRTC with a scale of its own
/// (randr's DPI, `x11/util/randr.rs:142-152`): displays at 0 ×1, 1920 ×1 and 3840 ×2.5 are in that
/// order — divided by their scales they would be 0, 1920 and 1536, and `N` from the left one would
/// jump to the right-most (Mutation: the origin always divided — this test fails). A window placed
/// on the ×2.5 one lands in its pixels.
#[test]
fn a1_x11_orders_by_its_pixels_whatever_the_scales() {
    let monitors = vec![
        (3, monitor("DP-2", (3840, 2160), (3840, 0), 2.5)),
        (1, monitor("eDP-1", (1920, 1080), (0, 0), 1.0)),
        (2, monitor("HDMI-1", (1920, 1080), (1920, 0), 1.0)),
    ];
    let (handles, displays) = listed(monitors, Some(&1), true, space(false, true));
    assert_eq!(names(&displays), ["eDP-1", "HDMI-1", "DP-2"]);
    assert_eq!(handles, [1, 2, 3]);
    assert_eq!(
        step(3, displays.current, 1),
        Some(1),
        "N from the left: the middle one"
    );
    // 1536×864 points from 1536: a 1000×700 window at 268, 82 points in, 670, 205 pixels.
    let placed = centred((1000.0, 700.0), (1000.0, 700.0), &displays.list[2]);
    assert_eq!(displays.list[2].physical(placed.at), (4510, 205));
}

/// The space a platform's origins are compared in: macOS's and Wayland's (no window position) are
/// logical, X11's — a window placeable, not macOS — pixels.
#[test]
fn the_order_space_is_the_platforms() {
    assert_eq!(space(true, true), Space::Logical, "macOS");
    assert_eq!(space(false, false), Space::Logical, "Wayland");
    assert_eq!(space(false, true), Space::Physical, "X11");
}

/// A1: the window's display is found by its monitor's handle; a monitor winit says the window is
/// on but does not list, or none, is no current display — and an empty list is no panic.
#[test]
fn a1_the_current_display_is_the_windows_monitor() {
    for (current, at) in [(Some(10), Some(2)), (Some(13), Some(0)), (Some(99), None)] {
        let (_, displays) = listed(desk(), current.as_ref(), true, Space::Logical);
        assert_eq!(displays.current, at, "{current:?}");
    }
    let (_, displays) = listed(desk(), None, false, Space::Logical);
    assert_eq!((displays.current, displays.placeable), (None, false));
    let none = Vec::<(u32, Monitor)>::new();
    let (handles, displays) = listed(none, Some(&10), true, Space::Physical);
    assert!(handles.is_empty() && displays.list.is_empty());
    assert_eq!(displays.current, None);
}

/// A1: the next and the previous display from each place, around the ends (Mutation: no wrap —
/// the last's next is none — this test fails); from none known the first or the last; none among
/// none.
#[test]
fn a1_next_and_previous_wrap_around_from_every_display() {
    let n = 3;
    let next: Vec<_> = (0..n).map(|c| step(n, Some(c), 1)).collect();
    let previous: Vec<_> = (0..n).map(|c| step(n, Some(c), -1)).collect();
    assert_eq!(next, [Some(1), Some(2), Some(0)]);
    assert_eq!(previous, [Some(2), Some(0), Some(1)]);
    assert_eq!(
        (step(2, Some(1), 1), step(2, Some(0), -1)),
        (Some(0), Some(1))
    );
    assert_eq!((step(n, None, 1), step(n, None, -1)), (Some(0), Some(2)));
    assert_eq!(
        step(n, Some(7), 1),
        Some(0),
        "a place past the list is none known"
    );
    assert_eq!((step(0, None, 1), step(0, Some(0), -1)), (None, None));
}

/// A1: the status row's words: `display 2/3 — <name> 3840×2160 ×1.5` — the physical size, winit's
/// scale at most two decimals, `?` for a display without a name.
#[test]
fn a1_the_status_line_names_the_display() {
    let m = monitor("DELL U2720Q", (3840, 2160), (0, 0), 1.5);
    assert_eq!(line(1, 3, &m), "display 2/3 — DELL U2720Q 3840×2160 ×1.5");
    let m = Monitor {
        name: None,
        ..monitor("", (2560, 1600), (0, 0), 2.0)
    };
    assert_eq!(line(0, 2, &m), "display 1/2 — ? 2560×1600 ×2");
    let m = monitor(" ", (1920, 1080), (0, 0), 1.25);
    assert_eq!(line(1, 2, &m), "display 2/2 — ? 1920×1080 ×1.25");
    assert_eq!(
        line(0, 2, &monitor("eDP-1", (1, 1), (0, 0), 1.0)),
        "display 1/2 — eDP-1 1×1 ×1"
    );
    assert_eq!(scale_text(1.3333), "1.33");
}

/// A1: a window goes to the middle of the display, its size kept where it fits; larger, it is
/// shrunk to the display's size, each side on its own, its content by as much as its frame.
#[test]
fn a1_the_window_is_centred_kept_or_shrunk() {
    // 1920×1080 points at (2560, 200).
    let right = monitor("Right", (1920, 1080), (2560, 200), 1.0);
    let kept = centred((800.0, 628.0), (800.0, 600.0), &right);
    assert_eq!(kept.at, (2560.0 + 560.0, 200.0 + 226.0));
    assert_eq!(kept.inner, None, "the size kept");
    let wide = centred((2400.0, 628.0), (2400.0, 600.0), &right);
    assert_eq!(wide.at, (2560.0, 200.0 + 226.0));
    assert_eq!(wide.inner, Some((1920.0, 600.0)), "only the width shrunk");
    let both = centred((2400.0, 1300.0), (2400.0, 1272.0), &right);
    assert_eq!(both.at, (2560.0, 200.0));
    assert_eq!(
        both.inner,
        Some((1920.0, 1052.0)),
        "the title bar kept out of the room"
    );
    // A ×2 display: its room is in points.
    let laptop = monitor("Laptop", (3024, 1964), (-3024, 400), 2.0);
    let placed = centred((1000.0, 700.0), (1000.0, 672.0), &laptop);
    assert_eq!(placed.at, (-1512.0 + 256.0, 200.0 + 141.0));
    assert_eq!(laptop.physical(placed.at), (-3024 + 512, 400 + 282));
    // A display that says no size (Wayland without a current mode): the window's kept.
    let none = monitor("Blank", (0, 0), (100, 0), 1.0);
    let placed = centred((800.0, 600.0), (800.0, 600.0), &none);
    assert_eq!((placed.at, placed.inner), ((100.0, 0.0), None));
    let odd = Monitor {
        scale: 0.0,
        ..right.clone()
    };
    assert_eq!(odd.room(), (1920.0, 1080.0), "a scale of 0 divides as 1");
}

/// A1: the shell's part of a move — full screen goes to the target display (the request carries
/// it), a window is placed on it.
#[test]
fn a1_a_full_screen_move_carries_its_target() {
    let monitor = monitor("Right", (1920, 1080), (2560, 200), 1.0);
    let asked = Move {
        to: 3,
        of: 4,
        monitor,
    };
    assert_eq!(
        plan(&asked, true, (800.0, 600.0), (800.0, 600.0)),
        Plan::FullScreen { to: 3 }
    );
    let placed = Placed {
        at: (2560.0 + 560.0, 200.0 + 240.0),
        inner: None,
    };
    assert_eq!(
        plan(&asked, false, (800.0, 600.0), (800.0, 600.0)),
        Plan::Window { to: 3, placed }
    );
}

/// A mover that keeps what it is asked to do, in order.
struct Told {
    frame: ((f64, f64), (f64, f64)),
    done: Vec<(&'static str, usize, Option<Placed>)>,
}

impl Mover for Told {
    fn frame(&self) -> ((f64, f64), (f64, f64)) {
        self.frame
    }

    fn hop(&mut self, to: usize, _on: &Monitor) {
        self.done.push(("hop", to, None));
    }

    fn place(&mut self, to: usize, _on: &Monitor, placed: Placed) {
        self.done.push(("place", to, Some(placed)));
    }
}

/// The one seam the shell and the test kit both go through ([`apply`]): full screen hops to the
/// target and places nothing; a window is placed where the plan says, from the frame the mover
/// gives, and nothing hops; what is done is the plan returned (Mutation: full screen dispatched to
/// placement — this test and the windows' fail).
#[test]
fn the_seam_hops_a_full_screen_and_places_a_window() {
    let right = monitor("Right", (1920, 1080), (2560, 200), 1.0);
    let asked = Move {
        to: 2,
        of: 3,
        monitor: right,
    };
    let frame = ((2400.0, 628.0), (2400.0, 600.0));
    let mut told = Told {
        frame,
        done: vec![],
    };
    assert_eq!(apply(&mut told, &asked, true), Plan::FullScreen { to: 2 });
    assert_eq!(told.done, [("hop", 2, None)]);
    let mut told = Told {
        frame,
        done: vec![],
    };
    let placed = Placed {
        at: (2560.0, 200.0 + 226.0),
        inner: Some((1920.0, 600.0)),
    };
    assert_eq!(
        apply(&mut told, &asked, false),
        Plan::Window { to: 2, placed }
    );
    assert_eq!(told.done, [("place", 2, Some(placed))]);
}

/// A full screen moved to another display and then left puts the window back on the display it is
/// on only on X11 — a window placeable, not macOS — where winit would put it at the corner of the
/// display full screen came from (Mutation: never — this test fails). Not after a full screen that
/// did not move, not on Wayland (no window position), not on macOS (its move left and entered
/// again, the window's frame kept on the new display).
#[test]
fn a_moved_full_screen_left_on_x11_puts_the_window_back() {
    assert!(rehome(true, true, false), "X11, after a move");
    let never = [
        (false, true, false),
        (true, false, false),
        (true, true, true),
        (false, false, true),
    ];
    for (hopped, placeable, macos) in never {
        assert!(
            !rehome(hopped, placeable, macos),
            "{hopped} {placeable} {macos}"
        );
    }
}

/// A window whose pass is the display keys alone, keeping what they said.
#[derive(Default)]
struct Keys {
    said: Vec<String>,
}

impl crate::gui::Window for Keys {
    fn ui(&mut self, ui: &mut egui::Ui) {
        if let Some(said) = keys(ui.ctx(), false) {
            self.said.push(said.text);
        }
    }

    fn ready(&self) -> bool {
        true
    }
}

/// A terminal has none of the keys (17 §4, window-only): `N` and `Shift+N` there say nothing and
/// ask nothing, a list given or not — where a window's pass with the same list moves.
#[test]
fn a_terminal_has_no_display_keys() {
    use crate::gui::testkit::Driver;
    for terminal in [true, false] {
        let mut drv = Driver::new(400.0, 300.0);
        if terminal {
            crate::gui::mark_terminal(&drv.ctx);
        }
        drv.displays = Some(three(true));
        let mut win = Keys::default();
        drv.key(&mut win, Key::N, Modifiers::NONE);
        drv.key(&mut win, Key::N, Modifiers::SHIFT);
        let moved = drv.moves.len();
        match terminal {
            true => assert_eq!((win.said.len(), moved), (0, 0), "{:?}", win.said),
            false => assert_eq!(
                win.said,
                [
                    "display 3/3 — Right 3840×2160 ×1.5",
                    "display 2/3 — Middle 2560×1440 ×1"
                ]
            ),
        }
    }
}

/// A window whose pass says whether the shell would read the displays for it ([`wanted`]).
#[derive(Default)]
struct Wanted(Vec<bool>);

impl crate::gui::Window for Wanted {
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.0.push(wanted(ui.ctx()));
    }

    fn ready(&self) -> bool {
        true
    }
}

/// The shell reads the displays for a pass whose input holds an `N` or `F` press, with any
/// modifiers — a key typed reaches the pass's input before the window's pass, where the shell asks
/// (a scripted run's keys are played inside the window's pass: the shell reads the displays for
/// every pass of one) — and not for a release, another key or no key.
#[test]
fn the_shell_reads_the_displays_for_an_n_or_f_press() {
    use crate::gui::testkit::Driver;
    let key = |key, pressed, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    let (none, shift) = (Modifiers::NONE, Modifiers::SHIFT);
    let mut drv = Driver::new(400.0, 300.0);
    let mut win = Wanted::default();
    for (events, read) in [
        (vec![key(Key::N, true, none)], true),
        (vec![key(Key::N, true, shift)], true),
        (vec![key(Key::N, true, Modifiers::COMMAND)], true),
        (vec![key(Key::N, false, none)], false),
        // `Shift+F`'s span (PL-span) needs the list too.
        (
            vec![key(Key::M, true, none), key(Key::F, true, shift)],
            true,
        ),
        (
            vec![key(Key::M, true, none), key(Key::F, false, shift)],
            false,
        ),
        (vec![], false),
    ] {
        win.0.clear();
        drv.frame(&mut win, events.clone(), none);
        assert_eq!(win.0.last(), Some(&read), "{events:?}");
    }
}

/// The help's line is one text (T27): its keys and that they are the window's.
#[test]
fn the_help_line_says_in_the_window() {
    let (keys, what) = key_line();
    assert_eq!(keys, "N · Shift+N");
    assert!(what.ends_with("(in the window)"), "{what}");
}

// PL-span (17 §4, A1): the slices of a picture over fake monitor lists, the viewports asked for,
// what reaches the window from them.

/// `monitors` listed in `space`, the window on the one at `current` (their handles their places).
fn desk_of(monitors: Vec<Monitor>, current: usize, space: Space) -> Displays {
    let handled = monitors.into_iter().enumerate().collect();
    listed(handled, Some(&current), space == Space::Physical, space).1
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
}

/// Each slice's display, the picture's part it shows (source, in picture units) and where (dest,
/// in its viewport's points): none where it shows nothing.
fn parts(span: &Span) -> Vec<(usize, Option<(Rect, Rect)>)> {
    let part = |s: &Slice| s.part.map(|p| (p.source, p.dest));
    span.slices.iter().map(|s| (s.display, part(s))).collect()
}

/// A1: two displays side by side, a 16:9 picture contained in their 32:9 box — the middle of it,
/// half on each: the left one shows the picture's left half at its right, the right one its right
/// half at its left; the texture's coordinates the same halves. A picture as wide as the box fills
/// both.
#[test]
fn a1_span_side_by_side() {
    let monitors = vec![
        monitor("A", (1920, 1080), (0, 0), 1.0),
        monitor("B", (1920, 1080), (1920, 0), 1.0),
    ];
    let displays = desk_of(monitors, 0, Space::Logical);
    let span = span(&displays, egui::vec2(1920.0, 1080.0)).expect("a span");
    assert_eq!(span.bounds, rect(0.0, 0.0, 3840.0, 1080.0));
    assert_eq!(span.picture, rect(960.0, 0.0, 2880.0, 1080.0));
    let left = (
        rect(0.0, 0.0, 960.0, 1080.0),
        rect(960.0, 0.0, 1920.0, 1080.0),
    );
    let right = (
        rect(960.0, 0.0, 1920.0, 1080.0),
        rect(0.0, 0.0, 960.0, 1080.0),
    );
    assert_eq!(parts(&span), [(0, Some(left)), (1, Some(right))]);
    let uv = |s: &Slice| s.part.map(|p| p.uv);
    assert_eq!(uv(&span.slices[0]), Some(rect(0.0, 0.0, 0.5, 1.0)));
    assert_eq!(uv(&span.slices[1]), Some(rect(0.5, 0.0, 1.0, 1.0)));
    assert_eq!(span.slices[1].picture, rect(-960.0, 0.0, 960.0, 1080.0));
    assert_eq!(span.slices[1].size, egui::vec2(1920.0, 1080.0));
    let wide = super::span(&displays, egui::vec2(3840.0, 1080.0)).unwrap();
    let whole = |x0, x1| Some((rect(x0, 0.0, x1, 1080.0), rect(0.0, 0.0, 1920.0, 1080.0)));
    assert_eq!(
        parts(&wide),
        [(0, whole(0.0, 1920.0)), (1, whole(1920.0, 3840.0))]
    );
}

/// A1: two displays stacked, a tall picture over both: the top one shows its upper half, the
/// bottom one its lower half, each in the middle of its width.
#[test]
fn a1_span_stacked() {
    let monitors = vec![
        monitor("Below", (2560, 1440), (0, 1440), 1.0),
        monitor("Above", (2560, 1440), (0, 0), 1.0),
    ];
    let displays = desk_of(monitors, 0, Space::Logical);
    let span = span(&displays, egui::vec2(1280.0, 2880.0)).unwrap();
    assert_eq!(span.bounds, rect(0.0, 0.0, 2560.0, 2880.0));
    let dest = rect(640.0, 0.0, 1920.0, 1440.0);
    let top = (rect(0.0, 0.0, 1280.0, 1440.0), dest);
    let bottom = (rect(0.0, 1440.0, 1280.0, 2880.0), dest);
    assert_eq!(parts(&span), [(0, Some(top)), (1, Some(bottom))]);
    assert_eq!(displays.list[0].name.as_deref(), Some("Above"));
}

/// A1: displays of different sizes, their tops aligned: the box is the larger one's height, and
/// the smaller display shows only its share — the picture's rows below it are seen nowhere. The
/// status row says the box: `span: 2 displays — 4480×1440`.
#[test]
fn a1_span_different_sizes() {
    let monitors = vec![
        monitor("Big", (2560, 1440), (0, 0), 1.0),
        monitor("Small", (1920, 1080), (2560, 0), 1.0),
    ];
    let displays = desk_of(monitors, 1, Space::Logical);
    let span = span(&displays, egui::vec2(4480.0, 1440.0)).unwrap();
    assert_eq!(span_words(&span), "span: 2 displays — 4480×1440");
    let big = (
        rect(0.0, 0.0, 2560.0, 1440.0),
        rect(0.0, 0.0, 2560.0, 1440.0),
    );
    let small = (
        rect(2560.0, 0.0, 4480.0, 1080.0),
        rect(0.0, 0.0, 1920.0, 1080.0),
    );
    assert_eq!(parts(&span), [(0, Some(big)), (1, Some(small))]);
}

/// A1, macOS and Wayland: laid out in logical points — a ×2 laptop (3024×1964 pixels, 1512×982
/// points) beside a ×1 display: the box is 4072×1440 points and each viewport's slice is in its
/// own points.
#[test]
fn a1_span_scales_in_logical_points() {
    let monitors = vec![
        monitor("Built-in", (3024, 1964), (0, 0), 2.0),
        monitor("External", (2560, 1440), (1512, 0), 1.0),
    ];
    let displays = desk_of(monitors, 0, space(true, true));
    let span = span(&displays, egui::vec2(4072.0, 1440.0)).unwrap();
    assert_eq!(span.bounds, rect(0.0, 0.0, 4072.0, 1440.0));
    let laptop = (rect(0.0, 0.0, 1512.0, 982.0), rect(0.0, 0.0, 1512.0, 982.0));
    let external = (
        rect(1512.0, 0.0, 4072.0, 1440.0),
        rect(0.0, 0.0, 2560.0, 1440.0),
    );
    assert_eq!(parts(&span), [(0, Some(laptop)), (1, Some(external))]);
    assert_eq!(span.slices[0].size, egui::vec2(1512.0, 982.0), "points");
}

/// A1, X11: laid out in its pixels, one space for every display — a ×2 display of 3840×2160
/// pixels right of a ×1 one of 1920 is 3840 pixels wide in the box, and its viewport's slice is in
/// its own points, half its pixels (Mutation: the slices laid out in logical points whatever the
/// platform — the ×2 display at 960 over the ×1 one — this test fails).
#[test]
fn a1_span_x11_in_its_pixels() {
    let monitors = vec![
        monitor("eDP-1", (1920, 1080), (0, 0), 1.0),
        monitor("DP-2", (3840, 2160), (1920, 0), 2.0),
    ];
    let displays = desk_of(monitors, 0, space(false, true));
    assert_eq!(displays.space, Space::Physical);
    let span = span(&displays, egui::vec2(5760.0, 2160.0)).unwrap();
    assert_eq!(span.bounds, rect(0.0, 0.0, 5760.0, 2160.0));
    let edp = (
        rect(0.0, 0.0, 1920.0, 1080.0),
        rect(0.0, 0.0, 1920.0, 1080.0),
    );
    let dp = (
        rect(1920.0, 0.0, 5760.0, 2160.0),
        rect(0.0, 0.0, 1920.0, 1080.0),
    );
    assert_eq!(parts(&span), [(0, Some(edp)), (1, Some(dp))]);
    assert_eq!(span.slices[1].area, rect(1920.0, 0.0, 5760.0, 2160.0));
    assert_eq!(span.slices[1].size, egui::vec2(1920.0, 1080.0));
    assert_eq!(span.slices[1].picture, rect(-960.0, 0.0, 1920.0, 1080.0));
}

/// A1: a gap between two displays keeps its share of the picture, seen nowhere — as a bezel —
/// so the picture does not jump across it: the right one's part starts 100 units past the left
/// one's end.
#[test]
fn a1_span_a_gap_between_displays() {
    let monitors = vec![
        monitor("A", (1920, 1080), (0, 0), 1.0),
        monitor("B", (1920, 1080), (2020, 0), 1.0),
    ];
    let displays = desk_of(monitors, 0, Space::Logical);
    let span = span(&displays, egui::vec2(3940.0, 1080.0)).unwrap();
    assert_eq!(span.bounds, rect(0.0, 0.0, 3940.0, 1080.0));
    let a = (
        rect(0.0, 0.0, 1920.0, 1080.0),
        rect(0.0, 0.0, 1920.0, 1080.0),
    );
    let b = (
        rect(2020.0, 0.0, 3940.0, 1080.0),
        rect(0.0, 0.0, 1920.0, 1080.0),
    );
    assert_eq!(parts(&span), [(0, Some(a)), (1, Some(b))]);
}

/// A1: one display is no span, nor an empty list; a display that says no size (Wayland without a
/// current mode) is left out of the box and shows nothing — no panic.
#[test]
fn a1_no_span_with_one_display() {
    let shape = egui::vec2(1920.0, 1080.0);
    assert_eq!(span(&one(), shape), None);
    assert_eq!(span(&Displays::default(), shape), None);
    let monitors = vec![
        monitor("A", (1920, 1080), (0, 0), 1.0),
        monitor("Blank", (0, 0), (5000, 0), 1.0),
    ];
    let span = span(&desk_of(monitors, 0, Space::Logical), shape).unwrap();
    assert_eq!(span.bounds, rect(0.0, 0.0, 1920.0, 1080.0));
    assert_eq!(span.slices[1].part, None);
    let blank = vec![
        monitor("A", (0, 0), (0, 0), 1.0),
        monitor("B", (0, 0), (9, 0), 1.0),
    ];
    assert_eq!(super::span(&desk_of(blank, 0, Space::Logical), shape), None);
}

/// A1: the viewports a span asks for — one per display but the window's, which draws its own
/// slice: on macOS each borderless over its display's points, elsewhere full screen on it; the
/// window's texture in each. None while the full screen is the window's own or none (the pass a
/// close goes through among them), in a run that does not act on the screen, with one display or
/// the window's not known (Mutation: a viewport asked for whatever the full screen — none closed
/// on leaving the span — this test fails). Without a picture this pass, the viewports stay, black.
#[test]
fn a1_the_viewports_a_span_asks_for() {
    use super::super::Display;
    let displays = three(true);
    let tex = TextureId::User(7);
    let picture = Some((tex, egui::vec2(2160.0, 1440.0)));
    let span = Some(Display::Span);
    let shown = viewports(span, Some(&displays), picture, true, true);
    let at: Vec<_> = shown.iter().map(|v| (v.slice.display, v.place)).collect();
    let over = |x: f32, w: f32, h: f32| Place::Over {
        at: egui::pos2(x, 0.0),
        size: egui::vec2(w, h),
    };
    assert_eq!(
        at,
        [
            (0, over(-1920.0, 1920.0, 1080.0)),
            (2, over(2560.0, 2560.0, 1440.0))
        ]
    );
    assert!(shown.iter().all(|v| v.tex == Some(tex)));
    let names: Vec<_> = shown.iter().map(|v| v.monitor.name.as_deref()).collect();
    assert_eq!(names, [Some("Left"), Some("Right")]);
    let elsewhere = viewports(span, Some(&displays), picture, true, false);
    let places: Vec<_> = elsewhere.iter().map(|v| v.place).collect();
    assert_eq!(places, [Place::Full(0), Place::Full(2)]);
    let unknown = Displays {
        current: None,
        ..displays.clone()
    };
    for (full, displays, acting) in [
        (Some(Display::Current), Some(&displays), true),
        (None, Some(&displays), true),
        (span, Some(&displays), false),
        (span, Some(&unknown), true),
        (span, None, true),
    ] {
        let none = viewports(full, displays, picture, acting, true);
        assert!(none.is_empty(), "{full:?} acting {acting}: {none:?}");
    }
    assert!(viewports(span, Some(&one()), picture, true, true).is_empty());
    let black = viewports(span, Some(&displays), None, true, true);
    assert_eq!(black.len(), 2);
    assert!(black
        .iter()
        .all(|v| v.tex.is_none() && v.slice.part.is_none()));
}

/// What a span viewport's input gives the window: its keys, pressed and let go, and typed text —
/// not its pointer, its wheel or a clipboard event.
#[test]
fn a_span_viewports_keys_reach_the_window() {
    let key = |pressed| egui::Event::Key {
        key: Key::F,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    };
    let events = [
        egui::Event::PointerMoved(egui::pos2(1.0, 2.0)),
        key(true),
        egui::Event::Text("F".to_string()),
        egui::Event::Copy,
        key(false),
    ];
    let reached = forwarded(&events);
    assert_eq!(
        reached,
        [key(true), egui::Event::Text("F".to_string()), key(false)]
    );
}

/// The help's `Shift+F` line is one text (T27): its key and that it is the window's.
#[test]
fn the_span_help_line_says_in_the_window() {
    let (keys, what) = span_line();
    assert_eq!(keys, "Shift+F");
    assert!(what.ends_with("in the window)"), "{what}");
}

// PL-span fix round 1: a viewport is its display's, whatever its place; what full-screen windows
// measure; which pass reads the list; the keys of a viewport.

/// The span's viewports full screen on a display (elsewhere than macOS), each its id and place.
fn placed(shown: &[Viewport]) -> Vec<(egui::ViewportId, usize)> {
    (shown.iter())
        .filter_map(|v| match v.place {
            Place::Full(at) => Some((v.id, at)),
            Place::Over { .. } => None,
        })
        .collect()
}

/// A1: a span viewport is its display's — its id the display's, not its place in the list. Three
/// displays, the window on the left one: unplugging the middle one leaves the right one's
/// viewport its own (the same id) and puts it on its display again, its place having changed; the
/// middle one's id is gone, not reused. Plugged in again, the middle one gets its own viewport
/// and both are put on their displays — no two on one display (Mutation: the id by the list's
/// place — the right display handed the unplugged one's window, nothing put again — this test
/// fails).
#[test]
fn a1_a_span_viewport_is_its_displays_not_its_place() {
    use super::super::Display;
    let span = Some(Display::Span);
    let mut all = three(false);
    all.current = Some(0);
    let first = viewports(span, Some(&all), None, true, false);
    let (middle, right) = (first[0].id, first[1].id);
    assert_ne!(middle, right);
    let before = placed(&first);
    assert_eq!(before, [(middle, 1), (right, 2)]);
    assert_eq!(retargets(&[], &before), [middle, right], "new: put there");
    assert!(
        retargets(&before, &before).is_empty(),
        "as they were: nothing again"
    );
    let mut two = all.clone();
    two.list.remove(1);
    let after = viewports(span, Some(&two), None, true, false);
    assert_eq!(
        placed(&after),
        [(right, 1)],
        "the right one's own viewport, its new place"
    );
    assert_eq!(retargets(&before, &placed(&after)), [right]);
    let again = viewports(span, Some(&all), None, true, false);
    let now = placed(&again);
    assert_eq!(now, [(middle, 1), (right, 2)]);
    assert_eq!(retargets(&placed(&after), &now), [middle, right]);
}

/// What a span viewport is made with: undecorated and not made active, over its display's points
/// on macOS, elsewhere full screen on winit's monitor — none where winit's list does not have it.
#[test]
fn a_span_viewport_is_made_as_its_platform_places_it() {
    use super::super::Display;
    let shown = viewports(Some(Display::Span), Some(&three(true)), None, true, true);
    let over = builder(&shown[1], None).expect("macOS needs no index");
    assert_eq!(over.position, Some(egui::pos2(2560.0, 0.0)));
    assert_eq!(over.inner_size, Some(egui::vec2(2560.0, 1440.0)));
    assert_eq!(
        (over.decorations, over.active, over.monitor),
        (Some(false), Some(false), None)
    );
    let shown = viewports(Some(Display::Span), Some(&three(false)), None, true, false);
    let full = builder(&shown[1], Some(4)).expect("on winit's 5th");
    assert_eq!((full.monitor, full.position), (Some(4), None));
    assert_eq!((full.decorations, full.active), (Some(false), Some(false)));
    assert!(builder(&shown[1], None).is_none(), "not in winit's list");
}

/// A1, Wayland at 150 %: a full-screen window on the laptop's output measures 2560×1440 points
/// where the list says 1920×1080 — kept, and the list given with it lays the span out on it: its
/// room, the box and its slice (Mutation: what was measured not given to the list — this test
/// fails). Measured only where the list is in points and the window says it is full screen; the
/// same again changes nothing; the log's line where it is more than a point off.
#[test]
fn a1_a_measured_room_lays_the_span_out() {
    let listed = wayland_at_150();
    let laptop = listed.list[0].clone();
    assert_eq!(laptop.room(), (1920.0, 1080.0), "as listed");
    let shape = egui::vec2(4480.0, 1440.0);
    let mut rooms = Rooms::default();
    let size = Some(egui::vec2(2560.0, 1440.0));
    for (space, full) in [
        (Space::Physical, Some(true)),
        (Space::Logical, Some(false)),
        (Space::Logical, None),
    ] {
        assert_eq!(
            rooms.measure(&laptop, space, full, size),
            None,
            "{space:?} {full:?}"
        );
    }
    assert_eq!(
        rooms.measure(&laptop, Space::Logical, Some(true), None),
        None,
        "no size"
    );
    let changed = rooms.measure(&laptop, Space::Logical, Some(true), size);
    assert_eq!(changed, Some(((2560.0, 1440.0), (1920.0, 1080.0))));
    assert_eq!(
        rooms.measure(&laptop, Space::Logical, Some(true), size),
        None,
        "the same"
    );
    let measured = rooms.apply(listed.clone());
    assert_eq!(measured.list[0].room(), (2560.0, 1440.0));
    assert_eq!(
        measured.list[0].key(),
        laptop.key(),
        "what it is is as listed"
    );
    assert_eq!(
        measured.list[1].room(),
        (1920.0, 1080.0),
        "the other as listed"
    );
    let before = span(&listed, shape).unwrap();
    assert_eq!(before.bounds, rect(0.0, 0.0, 4480.0, 1080.0));
    assert_eq!(before.slices[0].size, egui::vec2(1920.0, 1080.0));
    let after = span(&measured, shape).unwrap();
    assert_eq!(after.bounds, rect(0.0, 0.0, 4480.0, 1440.0));
    assert_eq!(after.slices[0].size, egui::vec2(2560.0, 1440.0));
    let part = after.slices[0].part.unwrap();
    assert_eq!(
        (part.source, part.dest),
        (
            rect(0.0, 0.0, 2560.0, 1440.0),
            rect(0.0, 0.0, 2560.0, 1440.0)
        )
    );
    let line = measured_words(0, 2, (2560.0, 1440.0), (1920.0, 1080.0));
    assert_eq!(
        line.as_deref(),
        Some("span: display 1/2 measured 2560x1440, listed 1920x1080")
    );
    assert_eq!(
        measured_words(0, 2, (1920.5, 1080.0), (1920.0, 1080.0)),
        None
    );
    // The same display measured again at another size: that one from then on.
    let other = Some(egui::vec2(2400.0, 1350.0));
    let changed = rooms.measure(&laptop, Space::Logical, Some(true), other);
    assert_eq!(changed, Some(((2400.0, 1350.0), (1920.0, 1080.0))));
    assert_eq!(rooms.apply(listed.clone()).list[0].room(), (2400.0, 1350.0));
    // Its resolution changed (2880×1800 pixels): another display by its key — laid out as listed
    // until measured, and what was measured of the old one forgotten, as it is listed no more.
    let mut changed = listed.clone();
    changed.list[0].size = [2880, 1800];
    let applied = rooms.apply(changed.clone());
    assert_eq!(applied.list[0].room(), (1440.0, 900.0), "as listed");
    assert_eq!(
        rooms.apply(listed).list[0].room(),
        (1920.0, 1080.0),
        "the old one forgotten"
    );
}

/// What a window's pass says of its display is its pass's screen, in points, with winit's word
/// that it is full screen — not `ViewportInfo::inner_rect`, which Wayland never gives (no window
/// position there; Mutation: the size read from `inner_rect` — nothing ever measured on Wayland
/// — this test and the kit's fail).
#[test]
fn a_full_screen_pass_reports_its_screen() {
    let ctx = egui::Context::default();
    let info = egui::ViewportInfo {
        fullscreen: Some(true),
        inner_rect: None,
        ..Default::default()
    };
    let raw = egui::RawInput {
        screen_rect: Some(rect(0.0, 0.0, 2560.0, 1440.0)),
        viewports: std::iter::once((egui::ViewportId::ROOT, info)).collect(),
        ..Default::default()
    };
    let mut said = (None, None);
    let mut out = ctx.run_ui(raw, |ui| said = ui.ctx().input(reported));
    out.textures_delta.clear();
    assert_eq!(said, (Some(true), Some(egui::vec2(2560.0, 1440.0))));
}

/// Which passes the shell reads the list for — the shell's rule and the kit's: every pass of a
/// scripted run, every pass of a span (it follows the list as displays go), a pass with a display
/// key; not a full screen of the window's own alone (Mutation: not for a span — every span ends
/// after its first pass — this test and the windows' fail).
#[test]
fn the_list_is_read_for_every_pass_of_a_span() {
    use super::super::Display;
    let n = egui::Event::Key {
        key: Key::N,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert!(reads(true, None, &[]));
    assert!(reads(false, Some(Display::Span), &[]));
    assert!(reads(false, None, &[n]));
    assert!(!reads(false, Some(Display::Current), &[]));
    assert!(!reads(false, None, &[]));
}

/// The keys of a span's viewports go after the window's own input — in a scripted run not at all.
#[test]
fn a_span_viewports_keys_follow_the_windows_input() {
    let text = |t: &str| egui::Event::Text(t.to_string());
    let mut events = vec![text("a")];
    with_span_keys(&mut events, vec![text("b")], false);
    assert_eq!(events, [text("a"), text("b")]);
    with_span_keys(&mut events, vec![text("c")], true);
    assert_eq!(events, [text("a"), text("b")]);
}
