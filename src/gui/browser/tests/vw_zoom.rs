//! VW-zoom (xtools ssot item 10, `.prd/08-viewer.md` §4a) in the file browser's viewer: `F`
//! full screen — the browser's rows hidden, Esc leaving full screen before the viewer, F3 both
//! together — and ← / → through the folder's images in the list's order, around the ends, the
//! list's bar following, full screen and contain / fill carried over, an edit asking first, a
//! file that does not decode said in place; on this machine and over real SFTP.

use super::*;
use crate::gui::Display;
use crate::remote::SftpRemote;

/// A folder `pics` of three images and a text file, in the list's order 1, 2, 3 — their sizes
/// in another order (the list sorts by name, 04-file-keys.md:103: no size sort yet) — and the
/// browser in it.
fn pics(fx: &mut Fx) {
    let dir = format!("{}/pics", fx.root);
    std::fs::create_dir(&dir).unwrap();
    for (name, side) in [("1.png", 40), ("2.png", 24), ("3.png", 32)] {
        image::RgbImage::from_pixel(side, side, image::Rgb([side as u8, 0, 0]))
            .save(format!("{dir}/{name}"))
            .unwrap();
    }
    std::fs::write(format!("{dir}/note.txt"), "between the pictures\n").unwrap();
    fx.b.list(Some(0), dir, None, None);
    fx.settle();
}

/// The file the viewer shows, by its name.
fn shown(fx: &Fx) -> String {
    let abs = &fx.b.viewer.as_ref().expect("a viewer").abs;
    crate::remote::split_parent(abs).1.to_string()
}

/// `F` in the viewer, then passes until the view says it is full screen (a loaded machine may
/// take passes more): a key after it meets the view as F left it.
fn full_screen_on(fx: &mut Fx) {
    fx.key(Key::F);
    fx.drv.until(&mut fx.b, 20, |b| {
        b.viewer
            .as_ref()
            .is_some_and(|v| v.embedded.window.full_screen())
    });
    fx.drv.idle(&mut fx.b, 1);
    assert_eq!(
        fx.drv.full_screen,
        Some(Display::Current),
        "full screen asked"
    );
}

/// Passes until the viewer holds the crop `C` made (an unsaved edit), then until it has
/// settled: the arrow after it meets the edit (`hold` asks `&mut`, so not through `until`).
fn crop_made(fx: &mut Fx) {
    let began = std::time::Instant::now();
    while (fx.b.viewer.as_mut()).map(|v| v.embedded.window.hold())
        != Some(crate::views::Hold::Unsaved)
    {
        assert!(
            began.elapsed() < crate::gui::testkit::HANG,
            "the crop never came"
        );
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    fx.settle();
}

/// One arrow, then passes until the folder's next image is on screen and ready.
fn step(fx: &mut Fx, key: Key) {
    fx.key(key);
    fx.drv
        .until(&mut fx.b, 20, |b| b.viewer.is_some() && b.ready());
}

/// VZ-1: `F` in the browser's viewer is full screen — the platform asked, the title row, the
/// F-key row and the browser's status row hidden, the image's own status row kept. Esc leaves
/// full screen first and the viewer stays; the next Esc leaves the viewer. (Mutation: without
/// the full-screen view state, the Esc is the viewer's Leave, which drops the rest of its input
/// — the view key after it — and this test fails.)
#[test]
fn vz1_f_is_full_screen_and_esc_leaves_it_before_the_viewer() {
    let mut fx = fixture();
    fx.open("photo.png");
    assert!(fx.drv.find_text("Exit   ").is_some(), "the F-key row");
    full_screen_on(&mut fx);
    fx.settle();
    assert!(fx.drv.find_text("Exit   ").is_none(), "no F-key row");
    assert!(
        fx.drv.text_starting_with("64×48").is_some(),
        "its status row"
    );
    assert!(fx.drv.find_text(&fx.framed(&fx.root)).is_none(), "no list");
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_some(), "the viewer stays");
    assert_eq!(fx.drv.full_screen, None, "full screen left");
    assert!(fx.drv.find_text("Exit   ").is_some(), "the F-key row again");
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none(), "the second Esc leaves the viewer");
    // Esc and a view key in one input: the Esc is full screen's own, so the rest of the input
    // meets the viewer as it is then — 2 chooses the hex view (an Esc that was the viewer's
    // Leave would drop it: 08 §4's "Leave wins").
    fx.open("photo.png");
    full_screen_on(&mut fx);
    one_input(&mut fx, &[(Key::Escape, ""), (Key::Num2, "2")]);
    fx.settle();
    assert_eq!(fx.drv.full_screen, None);
    assert!(fx.b.viewer.is_some());
    assert!(hex_shown(&fx), "view 2: the PNG's bytes");
}

/// 17 §4 (PL-display): the browser's viewer takes `N` / `Shift+N` as a window of its own does — the
/// browser's window moved to the next display, the image's status row naming it, the viewer kept;
/// full screen (`F`), its full screen moved to the previous one, still asked.
#[test]
fn pl_display_the_viewer_moves_the_browsers_window_and_its_full_screen() {
    use crate::gui::display::{tests::three, Plan};
    let mut fx = fixture();
    fx.open("photo.png");
    fx.drv.displays = Some(three(true));
    fx.key(Key::N);
    assert!(
        matches!(fx.drv.moves[..], [Plan::Window { to: 2, .. }]),
        "{:?}",
        fx.drv.moves
    );
    let right = "display 3/3 — Right 3840×2160 ×1.5";
    assert!(fx.drv.find_text(right).is_some(), "the image's status row");
    assert!(fx.b.viewer.is_some(), "the viewer stays");
    full_screen_on(&mut fx);
    fx.drv.key(&mut fx.b, Key::N, Modifiers::SHIFT);
    assert_eq!(fx.drv.moves[1..], [Plan::FullScreen { to: 1 }]);
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    assert!(fx.b.viewer.is_some(), "the viewer stays");
}

/// 17 §4 (PL-span): the browser's viewer takes `Shift+F` as a window of its own does — the picture
/// over the three displays, the browser's rows hidden, a viewport over each other display; Esc
/// leaves the span first (full screen on the window's display, no viewport), the viewer kept.
#[test]
fn pl_span_the_viewer_spans_every_display() {
    use crate::gui::display::tests::three;
    let mut fx = fixture();
    fx.open("photo.png");
    fx.drv.displays = Some(three(true));
    fx.drv.key(&mut fx.b, Key::F, Modifiers::SHIFT);
    fx.drv.until(&mut fx.b, 20, |b| {
        (b.viewer.as_ref()).is_some_and(|v| v.embedded.window.full_screen())
    });
    fx.drv.idle(&mut fx.b, 1);
    assert_eq!(fx.drv.full_screen, Some(Display::Span));
    let at: Vec<_> = fx.drv.spans.iter().map(|v| v.slice.display).collect();
    assert_eq!(at, [0, 2], "the left and right displays");
    assert!(fx.drv.find_text("Exit   ").is_none(), "no F-key row");
    fx.key(Key::Escape);
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    assert!(fx.drv.spans.is_empty());
    assert!(fx.b.viewer.is_some(), "the viewer stays");
}

/// One input of `keys` as egui-winit 0.37 sends them (08 §12): each key's press with its physical
/// key, its typed text when it types (`""`: none), its release.
fn one_input(fx: &mut Fx, keys: &[(Key, &str)]) {
    let press = |key, pressed| Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let mut input = Vec::new();
    for &(key, text) in keys {
        input.push(press(key, true));
        if !text.is_empty() {
            input.push(Event::Text(text.into()));
        }
        input.push(press(key, false));
    }
    fx.drv.frame(&mut fx.b, input, Modifiers::NONE);
}

/// The hex view of `photo.png` is on screen: the PNG's first bytes.
fn hex_shown(fx: &Fx) -> bool {
    fx.drv.text_starting_with("89 50 4E 47").is_some()
        || (fx.drv.texts().iter()).any(|(_, _, t)| t.contains("89 50 4E 47"))
}

/// Opens `photo.png`, makes its hex view (2) and shows the image again (1): the hex view is
/// kept hidden, so a 2 shows it at once.
fn hex_made(fx: &mut Fx) {
    fx.open("photo.png");
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    fx.drv.press_typed(&mut fx.b, Key::Num1, "1");
    fx.settle();
}

/// VZ-1b (08 §4: the keys of one input act in order): Esc and 2 in one input while the image is
/// full screen, its hex view made already, so 2 shows it at once — the Esc is full screen's own
/// and reaches the image before the switch: full screen left, the hex view on screen, the viewer
/// kept. (Mutation: the switch carried out before the view's pass — the hex view on screen with
/// the Esc, which leaves the viewer — and this test fails.)
#[test]
fn vz1b_esc_and_2_in_one_input_with_the_hex_view_made_keep_the_viewer() {
    let mut fx = fixture();
    hex_made(&mut fx);
    full_screen_on(&mut fx);
    one_input(&mut fx, &[(Key::Escape, ""), (Key::Num2, "2")]);
    fx.settle();
    assert_eq!(fx.drv.full_screen, None);
    assert!(fx.b.viewer.is_some(), "the viewer stays");
    assert!(hex_shown(&fx), "view 2: the PNG's bytes");
}

/// VZ-1c: VZ-1's Esc and 2 in one input, the hex view's make answering by the first look at it
/// (`Views::make_lands_first`: a loaded machine's pass held up after its worker began — VZ-1
/// failing on CI macOS, 2026-12-03 and 12-04, when that look was in the pass with the Esc): the
/// image has its Esc first, the hex view comes up after it, the viewer stays.
#[test]
fn vz1c_esc_and_2_in_one_input_whose_make_lands_at_once_keep_the_viewer() {
    let mut fx = fixture();
    fx.open("photo.png");
    full_screen_on(&mut fx);
    let viewer = fx.b.viewer.as_mut().expect("a viewer");
    viewer.views.make_lands_first = true;
    one_input(&mut fx, &[(Key::Escape, ""), (Key::Num2, "2")]);
    fx.settle();
    assert_eq!(fx.drv.full_screen, None);
    assert!(fx.b.viewer.is_some(), "the viewer stays");
    assert_eq!(fx.b.viewer.as_ref().unwrap().views.makes, 1, "made once");
    assert!(hex_shown(&fx), "view 2: the PNG's bytes");
}

/// VZ-1d (08 §4): any key passed on to the view on screen acts there before a view key later in
/// its input switches — the image's `0` (contain ↔ fill) then 2, the hex view kept hidden: the
/// image fills before the hex view shows, and shown again by 1 it is filling.
#[test]
fn vz1d_the_images_0_then_2_in_one_input_fills_it_first() {
    let mut fx = fixture();
    hex_made(&mut fx);
    one_input(&mut fx, &[(Key::Num0, "0"), (Key::Num2, "2")]);
    fx.settle();
    assert!(hex_shown(&fx), "view 2");
    fx.drv.press_typed(&mut fx.b, Key::Num1, "1");
    fx.settle();
    let window = &fx.b.viewer.as_ref().expect("a viewer").embedded.window;
    assert!(window.kept().fill, "the image's 0 filled it");
}

/// VW-orient (08 §4, §5): `R` then 2 in one input, full screen or not, the hex view kept hidden:
/// the image turns first — an edit — so the switch asks its close prompt over the turned image
/// (`90°`) rather than showing the hex view. (Mutation: the switch carried out first — the hex
/// view on screen, the R landing on it, no prompt — and this test fails.)
#[test]
fn vw_orient_r_then_2_in_one_input_turns_the_image_first() {
    for full in [false, true] {
        let mut fx = fixture();
        hex_made(&mut fx);
        if full {
            full_screen_on(&mut fx);
        }
        one_input(&mut fx, &[(Key::R, "r"), (Key::Num2, "2")]);
        // The prompt the switch asks for comes up in the passes after the image's: egui lays a
        // new modal out unseen in its first pass, and the browser can be ready before the
        // next — waited for itself (Linux, 2026-12-04: ready after one pass, the prompt unseen).
        let began = std::time::Instant::now();
        let texts = loop {
            let texts: Vec<String> = (fx.drv.texts().into_iter()).map(|(_, _, t)| t).collect();
            if texts.iter().any(|t| t.contains("Save the changes to")) {
                break texts;
            }
            assert!(
                began.elapsed() < crate::gui::testkit::HANG,
                "{full}: the image's close prompt never came: {texts:?}"
            );
            fx.drv.idle(&mut fx.b, 1);
        };
        assert!(!hex_shown(&fx), "{full}: not switched");
        let window = &mut fx.b.viewer.as_mut().expect("a viewer").embedded.window;
        assert!(
            matches!(window.hold(), crate::views::Hold::Unsaved),
            "{full}: an edit"
        );
        assert!(
            texts.iter().any(|t| t.contains("· 90°")),
            "{full}: said turned: {texts:?}"
        );
    }
}

/// VZ-1e (08 §4): the same the other way — the hex view's ↓ then 1 in one input, the image kept
/// hidden: the cursor moves a row before the image shows, and shown again by 2 the hex view has
/// it there.
#[test]
fn vz1e_the_hex_views_down_then_1_in_one_input_moves_its_cursor_first() {
    let mut fx = fixture();
    fx.open("photo.png");
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    assert!(hex_shown(&fx), "view 2");
    one_input(&mut fx, &[(Key::ArrowDown, ""), (Key::Num1, "1")]);
    fx.settle();
    assert!(!hex_shown(&fx), "view 1");
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    let window = &fx.b.viewer.as_ref().expect("a viewer").embedded.window;
    assert_eq!(
        window.byte_place(),
        Some(16),
        "the ↓ moved the cursor a row"
    );
}

/// VZ-1f (08 §4, §7.5): a key passed on to the view that brings up a question keeps the view
/// key after it from choosing, as a view key never chooses under one — F8 then 2 in one input on
/// a text file, its hex view made already: F8's list of encodings comes up over the text view and
/// keeps it; 2 shows nothing, and the encoding chosen from the list is the text view's. (Mutation:
/// the 2 carried out after the pass whatever came up — the hex view on screen under the list,
/// which then tells the hex window the encoding — and this test fails.)
#[test]
fn vz1f_f8_then_2_in_one_input_keeps_the_list_with_the_text_view() {
    let mut fx = fixture();
    fx.open("notes.txt");
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    fx.drv.press_typed(&mut fx.b, Key::Num1, "1");
    fx.settle();
    let text_view = |fx: &Fx| {
        let window = &fx.b.viewer.as_ref().expect("a viewer").embedded.window;
        window.encoding().map(|(enc, _)| enc)
    };
    let before = text_view(&fx).expect("the text view");
    one_input(&mut fx, &[(Key::F8, ""), (Key::Num2, "2")]);
    fx.settle();
    let listed = (fx.b.viewer.as_ref()).and_then(|v| v.views.status());
    assert!(
        listed
            .as_ref()
            .is_some_and(|s| s.text.contains("an encoding")),
        "F8's list is up: {listed:?}"
    );
    assert_eq!(text_view(&fx), Some(before), "the text view stays");
    fx.key(Key::ArrowDown);
    fx.key(Key::Enter);
    fx.settle();
    let after = text_view(&fx).expect("the text view, told the encoding");
    assert_ne!(after, before, "the encoding chosen is the text view's");
}

/// VZ-1g (08 §4): a key held down across a view key — V pressed in the hex view, then 1 and V's
/// release in one input on a sound: the release is the hex view's, whose press it was, and the
/// sound shown by 1 never hears it (the media window pastes at a V release it never saw pressed,
/// `media.rs` `clipboard`): nothing is pasted, nothing said about it.
#[test]
fn vz1g_a_release_after_a_view_key_is_the_view_it_was_pressed_in() {
    let tools = match crate::ffmpeg::resolve() {
        Ok(t) => t,
        Err(e) if std::env::var_os("SOPEN_REQUIRE_FFMPEG").is_some() => {
            panic!("SOPEN_REQUIRE_FFMPEG is set but {e}")
        }
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    };
    let mut fx = fixture();
    let wav = format!("{}/tone.wav", fx.root);
    let ok = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
        .arg(&wav)
        .status()
        .unwrap()
        .success();
    assert!(ok, "fixture");
    let root = fx.root.clone();
    fx.b.list(Some(0), root, None, None);
    fx.settle();
    fx.open("tone.wav");
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    let key = |key, pressed| Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    // V down in the hex view (viewing: its typed text is not read).
    let v = vec![key(Key::V, true), Event::Text("v".into())];
    fx.drv.frame(&mut fx.b, v, Modifiers::NONE);
    // 1, and V let go, in one input.
    let input = vec![
        key(Key::Num1, true),
        Event::Text("1".into()),
        key(Key::Num1, false),
        key(Key::V, false),
    ];
    fx.drv.frame(&mut fx.b, input, Modifiers::NONE);
    fx.settle();
    let all: Vec<String> = fx.drv.texts().into_iter().map(|(_, _, t)| t).collect();
    assert!(
        all.iter().any(|t| t.starts_with("0:0")),
        "the sound on screen: {all:?}"
    );
    assert!(
        !all.iter().any(|t| t.contains("nothing to paste")),
        "no paste in the sound: {all:?}"
    );
}

/// VZ-2: F3 leaves the viewer and full screen together; so does a view key's hex view, which
/// shows no picture (full screen is asked for by the view that has it, every pass).
#[test]
fn vz2_f3_or_another_view_leaves_full_screen() {
    let mut fx = fixture();
    fx.open("photo.png");
    full_screen_on(&mut fx);
    fx.key(Key::F3);
    assert!(fx.b.viewer.is_none());
    assert_eq!(fx.drv.full_screen, None);
    fx.open("photo.png");
    full_screen_on(&mut fx);
    fx.drv.press_typed(&mut fx.b, Key::Num2, "2");
    fx.settle();
    assert_eq!(fx.drv.full_screen, None, "the hex view is not full screen");
    fx.drv.press_typed(&mut fx.b, Key::Num1, "1");
    fx.settle();
    assert_eq!(
        fx.drv.full_screen,
        Some(Display::Current),
        "the image view shown again is as it was"
    );
}

/// VZ-3: ← / → go through the folder's images in the list's order, around the ends, the text
/// file skipped: from 3, → → → → visit 1, 2, 3, 1; ← from 1 is 3. The bar follows. Full screen
/// and contain / fill carry over; the zoom starts again. (Mutation: no wrap — the step past the
/// last image finds none and this test fails.)
#[test]
fn vz3_arrows_step_through_the_folders_images_and_wrap() {
    let mut fx = fixture();
    pics(&mut fx);
    fx.open("3.png");
    full_screen_on(&mut fx);
    fx.key(Key::Num0);
    fx.drv.key(&mut fx.b, Key::Plus, Modifiers::SHIFT);
    // What the step carries is the view as it is now: wait for it.
    fx.drv.until(&mut fx.b, 20, |b| {
        b.viewer.as_ref().is_some_and(|v| {
            v.embedded.window.kept()
                == crate::gui::Kept {
                    full: true,
                    fill: true,
                    played: None,
                }
        })
    });
    let mut seen = Vec::new();
    for _ in 0..4 {
        step(&mut fx, Key::ArrowRight);
        seen.push(shown(&fx));
        assert_eq!(fx.current(), shown(&fx), "the bar follows");
    }
    assert_eq!(seen, ["1.png", "2.png", "3.png", "1.png"]);
    step(&mut fx, Key::ArrowLeft);
    assert_eq!(shown(&fx), "3.png");
    let window = &fx.b.viewer.as_ref().unwrap().embedded.window;
    assert!(window.full_screen(), "full screen carried over");
    assert_eq!(
        window.kept(),
        crate::gui::Kept {
            full: true,
            fill: true,
            played: None,
        }
    );
    assert_eq!(fx.drv.full_screen, Some(Display::Current));
    let status = fx.drv.text_starting_with("32×32").unwrap_or_default();
    assert!(status.contains("fill"), "the fit again, filling: {status}");
}

/// VZ-4: an edit on the image, then →: its close prompt asks first; Cancel stays on it, the
/// step dropped; Discard goes on to the next image.
#[test]
fn vz4_an_edit_then_an_arrow_asks_first() {
    let mut fx = fixture();
    pics(&mut fx);
    fx.open("1.png");
    // A crop of the image: an unsaved edit.
    let disp = viewer_map(&fx);
    let (a, b) = (disp.left_top() + Vec2::splat(2.0), disp.center());
    fx.drv.drag(&mut fx.b, PointerButton::Primary, a, b);
    fx.key(Key::C);
    crop_made(&mut fx);
    fx.key(Key::ArrowRight);
    fx.settle();
    assert_eq!(shown(&fx), "1.png", "not yet");
    assert!(fx.drv.find_text("Discard").is_some(), "the close prompt");
    fx.drv.click_text(&mut fx.b, "Cancel");
    fx.settle();
    assert_eq!(shown(&fx), "1.png", "Cancel stays");
    assert!(fx.b.step_after.is_none(), "the step dropped");
    fx.key(Key::ArrowRight);
    fx.settle();
    fx.drv.click_text(&mut fx.b, "Discard");
    fx.drv
        .until(&mut fx.b, 20, |b| b.viewer.is_some() && b.ready());
    assert_eq!(shown(&fx), "2.png", "Discard goes on");
    assert_eq!(fx.current(), "2.png");
}

/// VZ-4b: an edit, then →, then the prompt's Save: the step waits for the Save and goes on once
/// it has landed — the file holds the edit, the next image on screen, the bar on it.
#[test]
fn vz4b_the_prompts_save_then_the_step_goes_on() {
    let mut fx = fixture();
    pics(&mut fx);
    fx.open("1.png");
    let disp = viewer_map(&fx);
    let (a, b) = (disp.left_top() + Vec2::splat(2.0), disp.center());
    fx.drv.drag(&mut fx.b, PointerButton::Primary, a, b);
    fx.key(Key::C);
    crop_made(&mut fx);
    fx.key(Key::ArrowRight);
    fx.settle();
    assert!(fx.drv.find_text("Discard").is_some(), "the close prompt");
    fx.drv.click_text_on_top(&mut fx.b, "Save");
    fx.drv.until(&mut fx.b, 20, |b| {
        b.ready() && b.viewer.as_ref().is_some_and(|v| v.abs.ends_with("/2.png"))
    });
    assert_eq!(fx.current(), "2.png");
    let saved = image::open(format!("{}/pics/1.png", fx.root)).unwrap();
    assert!(saved.width() < 40, "1.png saved cropped: {}", saved.width());
}

/// Where the image viewer last drew its picture, from its rows' picture.
fn viewer_map(fx: &Fx) -> Rect {
    *fx.drv.pictures().first().expect("a picture drawn")
}

/// VZ-5: an image of the folder that does not decode, reached by →, says why in place — not the
/// hex view Enter gives way to (08 D10), whose arrows move its cursor — and → moves on.
#[test]
fn vz5_an_image_that_does_not_decode_is_said_in_place_and_arrows_go_on() {
    let mut fx = fixture();
    let dir = format!("{}/pics", fx.root);
    std::fs::create_dir(&dir).unwrap();
    image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
        .save(format!("{dir}/a.png"))
        .unwrap();
    std::fs::write(format!("{dir}/b.png"), b"not a picture").unwrap();
    image::RgbImage::from_pixel(9, 9, image::Rgb([1, 2, 3]))
        .save(format!("{dir}/c.png"))
        .unwrap();
    fx.b.list(Some(0), dir, None, None);
    fx.settle();
    fx.open("a.png");
    step(&mut fx, Key::ArrowRight);
    assert_eq!(shown(&fx), "b.png");
    assert!(
        fx.drv.find_text("Exit   ").is_some() && fx.drv.text_starting_with("00000000").is_none(),
        "not the hex view"
    );
    assert!(
        (fx.drv.texts().iter()).any(|(_, _, t)| t.contains("b.png") && t.contains(':')),
        "the reason on the status row"
    );
    step(&mut fx, Key::ArrowRight);
    assert_eq!(shown(&fx), "c.png");
}

/// VZ-6: over real SFTP (this machine's `sftp-server`) the steps go through the remote folder
/// as the list shows it, each image read through its stream.
#[test]
fn vz6_arrows_step_through_a_remote_folder() {
    if SftpRemote::local_server().is_none() {
        assert!(
            std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
            "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
        );
        eprintln!("skipping: no sftp-server");
        return;
    }
    let connect: Connect = Arc::new(|| {
        let server = SftpRemote::local_server().expect("sftp-server");
        Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
    });
    let mut fx = fixture_with(Some("box"), connect, None);
    pics(&mut fx);
    // Dual mode: Enter opens from the start (in preview mode it hands the preview over).
    fx.key(Key::F9);
    fx.open("2.png");
    step(&mut fx, Key::ArrowRight);
    assert_eq!(shown(&fx), "3.png");
    step(&mut fx, Key::ArrowRight);
    assert_eq!(shown(&fx), "1.png");
    assert_eq!(fx.current(), "1.png");
}

/// `SOPEN_KEYS`' `drag:DX/DY` (the receipts' drag): read as a primary drag by those points, and
/// played one step a pass into the raw input as the shell plays it, from the window's middle.
#[test]
fn a_drag_step_is_read_and_played_into_the_raw_input() {
    assert_eq!(
        parse_keys("Plus,drag:-200/-100").unwrap(),
        [
            Play::Key(Key::Plus, Modifiers::NONE),
            Play::Drag(Vec2::new(-200.0, -100.0))
        ]
    );
    assert!(parse_keys("drag:1").is_err());
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
        ..Default::default()
    };
    let ctx = egui::Context::default();
    crate::gui::queue_drag(&ctx, Vec2::new(-80.0, 40.0));
    let mut steps = Vec::new();
    for _ in 0..12 {
        raw.events.clear();
        crate::gui::play_drag(&ctx, &mut raw);
        steps.push(raw.events.clone());
    }
    let centre = Pos2::new(400.0, 300.0);
    assert!(matches!(
        steps[0].as_slice(),
        [Event::PointerMoved(p), Event::PointerButton { pressed: true, .. }] if *p == centre
    ));
    assert_eq!(steps[8], [Event::PointerMoved(Pos2::new(320.0, 340.0))]);
    assert!(matches!(
        steps[9].as_slice(),
        [Event::PointerButton { pressed: false, pos, .. }] if *pos == Pos2::new(320.0, 340.0)
    ));
    assert!(steps[10].is_empty() && steps[11].is_empty(), "played once");
}

/// 08 §4a: F1 in the browser's viewer lists the image's view keys too — 100 % by A alone (1 is
/// view 1 there).
#[test]
fn f1_in_the_viewer_lists_the_view_keys() {
    let mut fx = fixture();
    fx.open("photo.png");
    fx.key(Key::F1);
    fx.drv.idle(&mut fx.b, 2);
    let all: Vec<String> = fx.drv.texts().into_iter().map(|(_, _, t)| t).collect();
    let all = all.join("\n");
    for said in ["Full screen", "Contain ↔ fill", "folder's previous"] {
        assert!(all.contains(said), "{said:?} in:\n{all}");
    }
    assert!(!all.contains("A · 1"), "1 is view 1 here:\n{all}");
}

/// A close of the window the viewer refused (its prompt for an edit, then Cancel), a Save, then
/// →: the step goes to the next image — the refused close's `Quit` is not carried out by the
/// viewer's leaving for the step.
#[test]
fn vz7_a_step_after_a_refused_close_does_not_quit() {
    let mut fx = fixture();
    fx.drv.as_shell();
    pics(&mut fx);
    fx.open("1.png");
    let disp = viewer_map(&fx);
    let (a, b) = (disp.left_top() + Vec2::splat(2.0), disp.center());
    fx.drv.drag(&mut fx.b, PointerButton::Primary, a, b);
    fx.key(Key::C);
    crop_made(&mut fx);
    fx.drv
        .key(&mut fx.b, Key::W, crate::gui::testkit::command(false));
    fx.drv.idle(&mut fx.b, 2);
    assert_eq!(fx.drv.refused_closes, 1, "the viewer's prompt");
    fx.drv.click_text(&mut fx.b, "Cancel");
    fx.drv.idle(&mut fx.b, 2);
    fx.drv
        .key(&mut fx.b, Key::S, crate::gui::testkit::command(false));
    fx.drv.until(&mut fx.b, 20, |b| {
        b.ready()
            && b.viewer
                .as_ref()
                .is_some_and(|v| v.embedded.window.saves_landed() > 0)
    });
    step(&mut fx, Key::ArrowRight);
    assert!(!fx.drv.window_closed, "the window stays");
    assert_eq!(shown(&fx), "2.png");
}

/// 08 §4a: why ← / → went nowhere is said on the viewer's own status row, which full screen
/// keeps (the browser's is hidden there): a folder with one image.
#[test]
fn vz8_no_other_image_is_said_full_screen() {
    let mut fx = fixture();
    fx.open("photo.png");
    full_screen_on(&mut fx);
    fx.key(Key::ArrowRight);
    fx.drv.idle(&mut fx.b, 2);
    assert!(fx.b.viewer.is_some(), "the viewer stays");
    let all: Vec<String> = fx.drv.texts().into_iter().map(|(_, _, t)| t).collect();
    assert!(
        all.iter().any(|t| t.contains(NO_OTHER_IMAGE)),
        "said on the viewer's row: {all:?}"
    );
}

/// 10 §8, 08 §4a: a remote image in the terminal (its viewer the loading window, then the
/// image in it) goes full screen as a local one does — `F` hides the browser's title, F-key and
/// status rows.
#[test]
fn vz9_a_remote_image_in_the_terminal_is_full_screen_too() {
    if SftpRemote::local_server().is_none() {
        assert!(
            std::env::var_os("SOPEN_REQUIRE_SFTP_SERVER").is_none(),
            "SOPEN_REQUIRE_SFTP_SERVER is set but there is no sftp-server"
        );
        return;
    }
    let connect: Connect = Arc::new(|| {
        let server = SftpRemote::local_server().expect("sftp-server");
        Ok(Box::new(server) as Box<dyn RemoteFs + Send>)
    });
    let mut fx = fixture_with(Some("box"), connect, None);
    crate::gui::mark_terminal(&fx.drv.ctx);
    pics(&mut fx);
    fx.key(Key::F9);
    fx.open("2.png");
    assert!(fx.drv.text_starting_with("1Help").is_some() || fx.drv.find_text("Exit   ").is_some());
    full_screen_on(&mut fx);
    fx.settle();
    assert!(
        fx.drv.find_text("Exit   ").is_none() && fx.drv.text_starting_with("1Help").is_none(),
        "the browser's F-key row hidden"
    );
}

/// VW-orient in the browser's video view (08 §4a): `R` in view 1 turns the video — an edit the
/// view holds (a switch asks), its status row says `· 90°` — and `L` turns it back, nothing
/// held. Shift+L there is the loop, never a turn.
#[test]
fn vw_orient_r_turns_the_video_in_the_viewer() {
    let Some(tools) = crate::gui::media::fixtures::tools() else {
        return;
    };
    if crate::ffmpeg::fixtures::ffmpeg_major(&tools).is_some_and(|m| m < 6) {
        eprintln!("skipping: this ffmpeg cannot show a turn");
        return;
    }
    let mut fx = fixture();
    let clip = format!("{}/clip.mp4", fx.root);
    crate::gui::media::fixtures::make(
        &tools,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=128x64:rate=25:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
        Path::new(&clip),
    );
    let root = fx.root.clone();
    fx.b.list(Some(0), root, None, None);
    fx.settle();
    fx.open("clip.mp4");
    let held = |fx: &mut Fx| {
        let window = &mut fx.b.viewer.as_mut().expect("a viewer").embedded.window;
        window.hold()
    };
    fx.drv.press_typed(&mut fx.b, Key::R, "r");
    fx.settle();
    let texts: Vec<String> = (fx.drv.texts().into_iter()).map(|(_, _, t)| t).collect();
    assert!(
        texts.iter().any(|t| t.contains("64×128 · 90°")),
        "said turned: {texts:?}"
    );
    assert!(matches!(held(&mut fx), crate::views::Hold::Unsaved));
    fx.drv.key(&mut fx.b, Key::L, Modifiers::SHIFT);
    fx.drv.press_typed(&mut fx.b, Key::L, "l");
    fx.settle();
    assert!(matches!(held(&mut fx), crate::views::Hold::Clean));
    let texts: Vec<String> = (fx.drv.texts().into_iter()).map(|(_, _, t)| t).collect();
    // Upright again, its size line without a turn; Shift+L turned the loop off.
    assert!(
        texts.iter().any(|t| t.starts_with("128×64 · 25.00 fps")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t == "loop off"), "{texts:?}");
}
