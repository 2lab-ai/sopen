//! PL-tracks (17 §5) in the file browser's viewer: `#` reaches the media window of view 1 in
//! both key shapes and is no view key. No test here plays anything: the browser's media windows
//! have the device.

use super::*;
use crate::gui::media::fixtures::{self, Tone};
use crate::views::View;

/// The view on screen.
fn on(fx: &Fx) -> Option<View> {
    (fx.b.viewer.as_ref().expect("a viewer").views.set).on_screen()
}

/// Passes until a text on screen holds `said` — at most the hang's ceiling (a status row's line
/// comes a pass after the key that asks for it).
fn until_said(fx: &mut Fx, said: &str) {
    let began = std::time::Instant::now();
    while !fx.drv.texts().into_iter().any(|(_, _, t)| t.contains(said)) {
        assert!(
            began.elapsed() < crate::gui::testkit::HANG,
            "{said} never on screen"
        );
        fx.drv.idle(&mut fx.b, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// `#` in the browser's view 1 of a video with two audio streams, as the window sends it — Shift+3:
/// the digit key with Shift, then its text — and as a terminal does, its text alone: the next
/// stream each time, said on the view's row (`audio 2/2 — kor`, `audio 1/2`), and never the view
/// key 3 — the view stays the video's (08 §8: a digit with Shift is no view key).
#[test]
fn pl_tracks_hash_in_the_viewer_steps_the_stream_and_no_view() {
    let mut fx = fixture();
    let Some(tools) = fixtures::tools() else {
        return;
    };
    let dir = format!("{}/two", fx.root);
    std::fs::create_dir(&dir).unwrap();
    let korean = Tone {
        language: Some("kor"),
        ..Tone::of(880, 2, false)
    };
    let path = format!("{dir}/two.mkv");
    fixtures::tracks(
        &tools,
        Path::new(&path),
        4,
        true,
        &[Tone::of(440, 2, true), korean],
    );
    fx.b.list(Some(0), dir, None, None);
    fx.settle();
    fx.open("two.mkv");
    fx.drv.until(&mut fx.b, 30, |b| b.ready());
    assert_eq!(on(&fx), Some(View::Video));
    let key = |pressed| Event::Key {
        key: Key::Num3,
        physical_key: Some(Key::Num3),
        pressed,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    };
    let down = vec![key(true), Event::Text("#".into())];
    fx.drv.frame(&mut fx.b, down, Modifiers::SHIFT);
    fx.drv.frame(&mut fx.b, vec![key(false)], Modifiers::NONE);
    until_said(&mut fx, "audio 2/2 — kor");
    assert_eq!(on(&fx), Some(View::Video), "no view switch");
    fx.typed("#");
    until_said(&mut fx, "audio 1/2");
    assert_eq!(on(&fx), Some(View::Video), "no view switch");
}
