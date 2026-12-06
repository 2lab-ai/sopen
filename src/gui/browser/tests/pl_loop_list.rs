//! PL-loop-list (17 §5) in the file browser's viewer: `<` / `>` through the folder's videos and
//! sounds in the list's order — the bar following, an edit asking first, the speed, the mute and
//! a video's full screen kept, what goes nowhere said — a file dropped on the window opened as
//! Enter opens one, and a video opened again where it was left (resume, the state folder the
//! browser's). No test here plays anything: the browser's media windows have the device.

use super::*;
use crate::gui::media::fixtures;

/// `secs` s of `w`×`h` at 10 fps (FFV1) with a tone, at `path`.
fn video(tools: &crate::ffmpeg::Tools, path: &str, (w, h): (u32, u32), secs: u32) {
    let picture = format!("testsrc2=size={w}x{h}:rate=10:duration={secs}");
    let tone = format!("sine=frequency=440:sample_rate=48000:duration={secs}");
    let args = [
        "-f",
        "lavfi",
        "-i",
        &picture,
        "-f",
        "lavfi",
        "-i",
        &tone,
        "-c:v",
        "ffv1",
        "-c:a",
        "pcm_s16le",
    ];
    fixtures::make(tools, &args, Path::new(path));
}

/// A folder `clips` of two videos and a sound with an image and a text file between them — in
/// the list's order a.mkv, b.png, c.txt, d.mkv, e.wav — and the browser in it. `None` without
/// ffmpeg.
fn clips(fx: &mut Fx) -> Option<String> {
    let tools = fixtures::tools()?;
    let dir = format!("{}/clips", fx.root);
    std::fs::create_dir(&dir).unwrap();
    video(&tools, &format!("{dir}/a.mkv"), (160, 90), 2);
    image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
        .save(format!("{dir}/b.png"))
        .unwrap();
    std::fs::write(format!("{dir}/c.txt"), "between the clips\n").unwrap();
    video(&tools, &format!("{dir}/d.mkv"), (128, 72), 2);
    fixtures::tone(&tools, Path::new(&format!("{dir}/e.wav")), 2);
    fx.b.list(Some(0), dir.clone(), None, None);
    fx.settle();
    Some(dir)
}

/// The file the viewer shows, by its name.
fn shown(fx: &Fx) -> String {
    let abs = &fx.b.viewer.as_ref().expect("a viewer").abs;
    crate::remote::split_parent(abs).1.to_string()
}

/// `c` typed (its text alone, as a terminal sends it), then passes until the viewer shows
/// another file and has settled.
fn step(fx: &mut Fx, c: &str) {
    let before = shown(fx);
    fx.typed(c);
    after_step(fx, &before);
}

/// Passes until the viewer shows a file other than `before` and has settled.
fn after_step(fx: &mut Fx, before: &str) {
    fx.drv.until(&mut fx.b, 30, |b| {
        b.ready()
            && b.viewer
                .as_ref()
                .is_some_and(|v| !v.abs.ends_with(&format!("/{before}")))
    });
}

/// Passes until `shown` holds of what the last pass painted — at most the hang's ceiling. A
/// dialog, a prompt's button, is painted invisibly in the first pass it is drawn in (egui sizes a
/// new area first: egui 0.37 `containers/area.rs:482`, `:583`, `:691-692`), and a line said on
/// a status row comes a pass after the key that asks for it: neither is there for a fixed count
/// of passes after a key, nor once the browser has settled — which a fast machine is at once.
fn until_on_screen(fx: &mut Fx, what: &str, shown: impl Fn(&Driver) -> bool) {
    let began = std::time::Instant::now();
    while !shown(&fx.drv) {
        assert!(
            began.elapsed() < crate::gui::testkit::HANG,
            "{what} never on screen"
        );
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// [`until_on_screen`] for a text on screen that holds `said`.
fn until_said(fx: &mut Fx, said: &str) {
    until_on_screen(fx, said, |drv| {
        drv.texts().into_iter().any(|(_, _, t)| t.contains(said))
    });
}

/// [`until_on_screen`] for the control labelled `label` (a prompt's button).
fn until_labelled(fx: &mut Fx, label: &str) {
    until_on_screen(fx, label, |drv| drv.find_text(label).is_some());
}

/// 17 §5: from a.mkv, `>` `>` `>` visit d.mkv, e.wav and a.mkv again — the image and the text
/// skipped, around the end — and `<` from a.mkv is e.wav; the list's bar follows. The speed and
/// the mute carry to every file, a video's full screen to the next video; a sound has none, and
/// the browser's rows come back for it. (Mutation: `image_step` for the media viewer — b.png is
/// stepped to and this test fails.)
#[test]
fn pl_step_through_the_folders_videos_and_sounds_in_the_viewer() {
    let mut fx = fixture();
    if clips(&mut fx).is_none() {
        return;
    }
    fx.open("a.mkv");
    fx.typed("}");
    fx.drv.key(&mut fx.b, Key::M, Modifiers::SHIFT);
    fx.key(Key::F);
    fx.drv.until(&mut fx.b, 20, |b| {
        b.viewer
            .as_ref()
            .is_some_and(|v| v.embedded.window.full_screen())
    });
    let played = Some(crate::gui::Played {
        speed: 2.0,
        muted: true,
    });
    let mut seen = Vec::new();
    for k in 0..3 {
        if k == 0 {
            // `>` as the window sends it on a US layout: Shift and `.`, and its text.
            let before = shown(&fx);
            let key = |pressed| Event::Key {
                key: Key::Period,
                physical_key: Some(Key::Period),
                pressed,
                repeat: false,
                modifiers: Modifiers::SHIFT,
            };
            let down = vec![key(true), Event::Text(">".into())];
            fx.drv.frame(&mut fx.b, down, Modifiers::SHIFT);
            fx.drv.frame(&mut fx.b, vec![key(false)], Modifiers::NONE);
            after_step(&mut fx, &before);
        } else {
            step(&mut fx, ">");
        }
        let window = &fx.b.viewer.as_ref().unwrap().embedded.window;
        let kept = window.kept();
        seen.push((shown(&fx), window.full_screen(), kept.played));
        assert_eq!(fx.current(), shown(&fx), "the bar follows");
    }
    assert_eq!(
        seen,
        [
            ("d.mkv".to_string(), true, played),
            ("e.wav".to_string(), false, played),
            ("a.mkv".to_string(), false, played),
        ]
    );
    // The browser's rows back (a sound has no full screen).
    until_labelled(&mut fx, "Exit   ");
    step(&mut fx, "<");
    assert_eq!((shown(&fx), fx.current()), ("e.wav".into(), "e.wav".into()));
}

/// An edit, then `>`: the media window's close prompt asks first — Cancel stays on it, the step
/// dropped; Discard goes on. A folder with one video says why `>` goes nowhere, on the viewer's
/// own row, and the viewer stays.
#[test]
fn pl_step_an_edit_asks_first_and_a_lone_video_says_so() {
    let mut fx = fixture();
    let Some(dir) = clips(&mut fx) else {
        return;
    };
    fx.open("a.mkv");
    for key in [Key::I, Key::ArrowRight, Key::O, Key::Delete] {
        fx.key(key);
    }
    let hold = (fx.b.viewer.as_mut()).map(|v| v.embedded.window.hold());
    assert_eq!(hold, Some(crate::views::Hold::Unsaved), "an edit");
    // The edit's frame on screen first: the viewer ready, as a fast machine has it by now.
    fx.settle();
    fx.typed(">");
    until_labelled(&mut fx, "Discard");
    assert_eq!(shown(&fx), "a.mkv", "not yet: the close prompt asks");
    fx.drv.click_text(&mut fx.b, "Cancel");
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.step_after.is_none());
    assert_eq!(shown(&fx), "a.mkv", "Cancel stays");
    fx.typed(">");
    until_labelled(&mut fx, "Discard");
    fx.drv.click_text(&mut fx.b, "Discard");
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.viewer.is_some());
    assert_eq!((shown(&fx), fx.current()), ("d.mkv".into(), "d.mkv".into()));
    // One video alone.
    let solo = format!("{}/solo", fx.root);
    std::fs::create_dir(&solo).unwrap();
    std::fs::rename(format!("{dir}/d.mkv"), format!("{solo}/x.mkv")).unwrap();
    fx.key(Key::Escape);
    fx.b.list(Some(0), solo, None, None);
    fx.settle();
    fx.open("x.mkv");
    fx.typed(">");
    until_said(&mut fx, NO_OTHER_MEDIA);
    assert_eq!(shown(&fx), "x.mkv", "the viewer stays");
}

/// A file dropped on the window (17 §5) opens as Enter opens it: with no viewer, its viewer, the
/// bar on it; over a viewer, that one leaves first; a file of another folder opens without
/// moving the bar, and `>` from it says the list shows another folder; a folder is listed as
/// Enter enters one (over a viewer: said). A list of another machine's files takes none: said
/// why, nothing opened.
#[test]
fn pl_drop_a_file_on_the_browser_opens_it_as_enter_does() {
    let mut fx = fixture();
    let Some(dir) = clips(&mut fx) else {
        return;
    };
    fx.drv
        .drop_file(&mut fx.b, Path::new(&format!("{dir}/d.mkv")));
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.viewer.is_some());
    assert_eq!((shown(&fx), fx.current()), ("d.mkv".into(), "d.mkv".into()));
    fx.drv
        .drop_file(&mut fx.b, Path::new(&format!("{dir}/e.wav")));
    fx.drv.until(&mut fx.b, 30, |b| {
        b.ready() && b.viewer.as_ref().is_some_and(|v| v.abs.ends_with("/e.wav"))
    });
    assert_eq!(fx.current(), "e.wav");
    // A video of another folder: opened, and `>` from it goes nowhere — the list shows another.
    let elsewhere = format!("{}/solo.mkv", fx.root);
    video(&fixtures::tools().unwrap(), &elsewhere, (96, 54), 2);
    fx.drv.drop_file(&mut fx.b, Path::new(&elsewhere));
    fx.drv.until(&mut fx.b, 30, |b| {
        b.ready() && b.viewer.as_ref().is_some_and(|v| v.abs == elsewhere)
    });
    assert_eq!(fx.current(), "e.wav", "the bar where it was");
    fx.typed(">");
    until_said(&mut fx, "< / > go through the folder the list shows");
    assert_eq!(shown(&fx), "solo.mkv");
    let photo = format!("{}/photo.png", fx.root);
    fx.drv.drop_file(&mut fx.b, Path::new(&photo));
    fx.drv.until(&mut fx.b, 30, |b| {
        b.ready() && b.viewer.as_ref().is_some_and(|v| v.abs == photo)
    });
    assert_eq!(fx.current(), "e.wav", "the bar where it was");
    // A folder: not over a viewer (said); on the list, the active list goes there.
    let alpha = format!("{}/alpha", fx.root);
    fx.drv.drop_file(&mut fx.b, Path::new(&alpha));
    until_said(&mut fx, "is a folder: drop it on the list");
    assert_eq!(fx.b.viewer.as_ref().unwrap().abs, photo, "the viewer stays");
    fx.key(Key::Escape);
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.viewer.is_none());
    fx.drv.drop_file(&mut fx.b, Path::new(&alpha));
    fx.drv.until(&mut fx.b, 30, |b| {
        b.ready() && b.panels[b.active].dir == alpha
    });
    assert!(fx.b.viewer.is_none() && fx.b.opening.is_none());
    assert_eq!(
        fx.b.panels[fx.b.active].dir, alpha,
        "listed, as Enter on it"
    );
    // Another machine's list.
    let mut remote = fixture_with(Some("box"), local_connect(), None);
    remote
        .drv
        .drop_file(&mut remote.b, Path::new(&format!("{dir}/d.mkv")));
    remote.settle();
    assert!(remote.b.viewer.is_none() && remote.b.opening.is_none());
    assert!(
        remote.b.status.text.contains("this list shows box's files"),
        "{}",
        remote.b.status.text
    );
}

/// Resume through the browser (17 §5): a video handed over from its preview, moved to 6 s and
/// left (Esc) keeps its place in the browser's state folder; Enter on it again opens it there,
/// `resumed at 0:06 · Home: from the start` on its row. A scripted run's browser reads it and
/// writes nothing.
#[test]
fn pl_resume_in_the_browsers_viewer() {
    let mut fx = fixture();
    let Some(tools) = fixtures::tools() else {
        return;
    };
    let dir = format!("{}/long", fx.root);
    std::fs::create_dir(&dir).unwrap();
    video(&tools, &format!("{dir}/twelve.mkv"), (160, 90), 12);
    fx.b.list(Some(0), dir, None, None);
    fx.settle();
    fx.open("twelve.mkv");
    for _ in 0..6 {
        fx.key(Key::ArrowRight);
    }
    fx.key(Key::Escape);
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.viewer.is_none());
    let state = fx.cache.parent().unwrap().join("state");
    let kept = std::fs::read_to_string(state.join(crate::gui::media::resume::FILE)).unwrap();
    assert!(
        kept.contains("twelve.mkv") && kept.contains("\"at\":6.0"),
        "{kept}"
    );
    fx.open("twelve.mkv");
    until_said(&mut fx, "resumed at 0:06 · Home: from the start");
    fx.key(Key::Escape);
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.viewer.is_none());
    // A scripted run's browser reads the place and keeps none: its playhead is its script's.
    fx.b.keep_places(false);
    fx.open("twelve.mkv");
    until_said(&mut fx, "resumed at 0:06");
    fx.key(Key::ArrowRight);
    fx.key(Key::Escape);
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.viewer.is_none());
    let after = std::fs::read_to_string(state.join(crate::gui::media::resume::FILE)).unwrap();
    assert_eq!(after, kept, "nothing written");
}

/// A file dropped on the browser over a viewer with unsaved edits (17 §5's bar: no edit lost by
/// a drop): the viewer's close prompt asks first — Cancel keeps the file on screen with its
/// edits and drops the drop; Discard goes on to the dropped file.
#[test]
fn pl_drop_over_unsaved_edits_asks_first() {
    let mut fx = fixture();
    let Some(dir) = clips(&mut fx) else {
        return;
    };
    fx.open("a.mkv");
    for key in [Key::I, Key::ArrowRight, Key::O, Key::Delete] {
        fx.key(key);
    }
    let hold = |fx: &mut Fx| (fx.b.viewer.as_mut()).map(|v| v.embedded.window.hold());
    assert_eq!(hold(&mut fx), Some(crate::views::Hold::Unsaved), "an edit");
    // The edit's frame on screen first: the viewer ready, as a fast machine has it by now.
    fx.settle();
    let dropped = format!("{dir}/d.mkv");
    fx.drv.drop_file(&mut fx.b, Path::new(&dropped));
    until_labelled(&mut fx, "Discard");
    assert_eq!(shown(&fx), "a.mkv", "not yet: the close prompt asks");
    fx.drv.click_text(&mut fx.b, "Cancel");
    fx.drv
        .until(&mut fx.b, 30, |b| b.ready() && b.step_after.is_none());
    assert_eq!(shown(&fx), "a.mkv", "Cancel stays");
    assert_eq!(
        hold(&mut fx),
        Some(crate::views::Hold::Unsaved),
        "its edits kept"
    );
    fx.drv.drop_file(&mut fx.b, Path::new(&dropped));
    until_labelled(&mut fx, "Discard");
    fx.drv.click_text(&mut fx.b, "Discard");
    fx.drv.until(&mut fx.b, 30, |b| {
        b.ready() && b.viewer.as_ref().is_some_and(|v| v.abs == dropped)
    });
    assert_eq!(fx.current(), "d.mkv", "the bar on it");
}
