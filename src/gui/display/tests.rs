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
    listed(monitors, Some(&2), placeable).1
}

/// One display, the window's.
pub(crate) fn one() -> Displays {
    let monitors = vec![(1, monitor("Built-in", (3024, 1964), (0, 0), 2.0))];
    listed(monitors, Some(&1), true).1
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
    let (handles, displays) = listed(desk(), Some(&11), true);
    assert_eq!(names(&displays), ["Laptop", "Above", "Main", "Right"]);
    assert_eq!(handles, [13, 12, 10, 11], "the handles in the same order");
    assert_eq!(
        displays.current,
        Some(3),
        "the window's: Right, by its handle"
    );
    assert!(displays.placeable);
}

/// A1: the order is by logical points — macOS and Wayland give a physical origin, the logical one
/// times the display's own scale: a ×2 display 1000 points left of the main one is at -2000
/// physical, left of a ×1 display at -1500 points, which is right of it on the desk.
#[test]
fn a1_the_order_is_by_logical_points_across_scales() {
    let monitors = vec![
        (1, monitor("Narrow", (1500, 900), (-1500, 0), 1.0)),
        (2, monitor("Retina", (2000, 1800), (-2000, 0), 2.0)),
        (3, monitor("Main", (1920, 1080), (0, 0), 1.0)),
    ];
    let (_, displays) = listed(monitors, None, true);
    // Logical origins: Narrow -1500, Retina -1000, Main 0.
    assert_eq!(names(&displays), ["Narrow", "Retina", "Main"]);
    assert_eq!(displays.list[1].origin(), (-1000.0, 0.0));
    assert_eq!(displays.list[1].room(), (1000.0, 900.0));
}

/// A1: the window's display is found by its monitor's handle; a monitor winit says the window is
/// on but does not list, or none, is no current display — and an empty list is no panic.
#[test]
fn a1_the_current_display_is_the_windows_monitor() {
    for (current, at) in [(Some(10), Some(2)), (Some(13), Some(0)), (Some(99), None)] {
        let (_, displays) = listed(desk(), current.as_ref(), true);
        assert_eq!(displays.current, at, "{current:?}");
    }
    let (_, displays) = listed(desk(), None, false);
    assert_eq!((displays.current, displays.placeable), (None, false));
    let (handles, displays) = listed(Vec::<(u32, Monitor)>::new(), Some(&10), true);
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

/// The shell reads the displays for a pass whose input holds an `N` press, with any modifiers — a
/// key typed reaches the pass's input before the window's pass, where the shell asks (a scripted
/// run's keys are played inside the window's pass: the shell reads the displays for every pass of
/// one) — and not for a release, another key or no key.
#[test]
fn the_shell_reads_the_displays_for_an_n_press() {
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
        (
            vec![key(Key::M, true, none), key(Key::F, true, shift)],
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
