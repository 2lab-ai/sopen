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
    let press = |key, pressed| Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let input = vec![
        press(Key::Escape, true),
        press(Key::Escape, false),
        press(Key::Num2, true),
        Event::Text("2".into()),
        press(Key::Num2, false),
    ];
    fx.drv.frame(&mut fx.b, input, Modifiers::NONE);
    fx.settle();
    assert_eq!(fx.drv.full_screen, None);
    assert!(fx.b.viewer.is_some());
    assert!(
        fx.drv.text_starting_with("89 50 4E 47").is_some()
            || fx
                .drv
                .texts()
                .iter()
                .any(|(_, _, t)| t.contains("89 50 4E 47")),
        "view 2: the PNG's bytes"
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
            fill: true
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
