//! M40 (owner messages 17 and 40, 02 §4.3): a remote image previewed in a window reads through
//! the streamed image window — the thumbnail, then the pictures of the bytes so far, read to its
//! end while the bar rests — instead of a whole read before any picture. Every bound here is
//! counted from what the stream asked for and was given (`Counts::ranged`, `Counts::streamed`),
//! never from `read_to`: a whole read in ranged requests before the first picture fails them.
//! The link serves a file only up to a chosen offset while a test looks at the first picture
//! (`Counts::serve_below`), as the image window's own tests hold their `Fake`.

use super::*;
use crate::gui::image::stream_tests as fixtures;

/// The address of a window: the same one across a hand-over.
fn address(window: &dyn Window) -> usize {
    window as *const dyn Window as *const () as usize
}

/// The bytes a stream asked of `path` from the `from`th request on.
fn asked_since(fx: &Fx, path: &str, from: usize) -> u64 {
    let all = fx.counts.ranged.lock().unwrap();
    all.iter()
        .skip(from)
        .filter(|(p, _, _)| p == path)
        .map(|&(_, _, len)| u64::from(len))
        .sum()
}

/// M40, a PNG: previewed in a window, its first picture — the rows of its first quarter — is on
/// screen while the stream has been given no more of it than that quarter and one read step:
/// the link serves no further until the picture is there.
#[test]
fn m40_a_remote_png_shows_its_rows_by_a_quarter_fetched() {
    let Some(mut fx) = remote() else { return };
    let bytes = fixtures::png(1500, 1000, false);
    let size = bytes.len() as u64;
    assert!(size > 16 * STEP, "many read steps: {size}");
    let abs = fx.file("rows.png", &bytes);
    fx.counts.serve_below(quarter(size));
    let mut p = fx.preview(&abs);
    assert!(p.card().is_none(), "{}", card_why(&p));
    let mut drv = Driver::new(600.0, 500.0);
    let fetched = first_picture(&fx, &mut drv, &mut p);
    assert!(
        fetched <= size / 4 + STEP,
        "{fetched} of {size} bytes fetched by the first picture"
    );
    fx.counts.serve_all();
    assert_eq!(whole_reads(&fx), Vec::<String>::new());
}

/// M40, a JPEG with an Exif thumbnail: previewed in a window, its first picture is the
/// thumbnail, on screen while the stream has been given its header's blocks — no more than the
/// bytes up to its frame header and one read step: the link serves nothing past them until then.
#[test]
fn m40_a_remote_jpeg_shows_its_thumbnail_from_its_header() {
    let Some(mut fx) = remote() else { return };
    let plain = fixtures::progressive(3200, 2400, 35);
    let thumb = fixtures::exif(&fixtures::thumb(), 1, 20_000);
    let bytes = fixtures::with_segments(&plain, &[(0xE1, thumb)]);
    let size = bytes.len() as u64;
    assert!(size > 16 * STEP, "many read steps: {size}");
    let header = fixtures::sof_end(&bytes);
    let abs = fx.file("camera.jpg", &bytes);
    let block = crate::stream::BLOCK;
    fx.counts.serve_below(header.div_ceil(block) * block);
    let mut p = fx.preview(&abs);
    assert!(p.card().is_none(), "{}", card_why(&p));
    let mut drv = Driver::new(600.0, 500.0);
    let fetched = first_picture(&fx, &mut drv, &mut p);
    assert!(
        fetched <= header + STEP,
        "{fetched} of {size} bytes fetched by the first picture (its header ends at {header})"
    );
    assert!(
        drv.text_starting_with("3200×2400").is_some(),
        "the size line over it"
    );
    fx.counts.serve_all();
    assert_eq!(whole_reads(&fx), Vec::<String>::new());
}

/// M40: a remote image of 40 MiB — over the 32 MiB that made it the card — previews in a window,
/// its first picture by a quarter fetched; and neither the read budget nor the encoded one
/// (64 MiB) cards an image the streamed window reads, whatever they are set to.
#[test]
fn m40_a_40_mib_remote_image_previews_and_no_byte_budget_cards_it() {
    let Some(mut fx) = remote() else { return };
    let bytes = fixtures::png(3000, 4700, false);
    let size = bytes.len() as u64;
    assert!(size > 40 << 20, "{size}");
    let abs = fx.file("forty.png", &bytes);
    drop(bytes);
    fx.counts.serve_below(quarter(size));
    let mut p = fx.preview(&abs);
    assert!(p.card().is_none(), "{}", card_why(&p));
    let mut drv = Driver::new(600.0, 500.0);
    let fetched = first_picture(&fx, &mut drv, &mut p);
    assert!(fetched <= size / 4 + STEP, "{fetched} of {size}");
    drop(p);
    fx.counts.serve_all();
    let small = fx.file("small.png", &png(64, 48));
    let tiny = Limits {
        read: 10,
        image_bytes: 10,
        ..Limits::PREVIEW
    };
    let mut p = fx.preview_limited(&small, tiny);
    assert!(p.card().is_none(), "{}", card_why(&p));
    shown(&mut drv, &mut Host(&mut p.embedded.window));
    assert_eq!(drv.pictures().len(), 1, "the picture");
    assert_eq!(whole_reads(&fx), Vec::<String>::new());
}

/// M40 at the bound (06 §7.3's 512 MiB): a remote image over it previews its header — the size
/// line, `over the preview limit: Enter opens it` — having read its header's block and nothing
/// more, as long as the bar rests; handed over, the same window asks the memory line, still
/// nothing more read.
#[test]
fn m40_a_remote_image_over_512_mib_reads_its_header_only_and_enter_asks() {
    let Some(mut fx) = remote() else { return };
    let abs = fx.file("vast.png", &png_header(3000, 2000));
    grow(&abs, 600 << 20);
    let mut p = fx.preview(&abs);
    assert!(p.card().is_none(), "{}", card_why(&p));
    let mut drv = Driver::new(700.0, 500.0);
    {
        let mut win = Host(&mut p.embedded.window);
        passes(&mut drv, &mut win, "the preview's line", |d| {
            d.find_text("over the preview limit: Enter opens it")
                .is_some()
        });
        assert!(win.ready(), "nothing more comes while it is a preview");
        drv.idle(&mut win, 20);
    }
    assert_eq!(
        drv.text_starting_with("3000×2000").as_deref(),
        Some("3000×2000, 629.1 MB")
    );
    assert!(
        drv.find_text("Continue").is_none(),
        "a preview asks nothing"
    );
    let block = crate::stream::BLOCK;
    assert_eq!(
        stream_reads(&fx, &abs),
        vec![(0, block)],
        "its header's block"
    );
    let mut handed = p.hand_over().ok().expect("the live window, handed over");
    let mut win = Host(&mut handed.embedded.window);
    passes(&mut drv, &mut win, "the memory line", |d| {
        d.text_starting_with("reading this image needs 600 MB of memory (the file itself)")
            .is_some()
    });
    drv.idle(&mut win, 20);
    assert_eq!(
        stream_reads(&fx, &abs),
        vec![(0, block)],
        "still its header only"
    );
    assert_eq!(whole_reads(&fx), Vec::<String>::new());
}

/// M40 leaves a local image's preview as it was: read in place (no stream, no copy), decoded
/// there, the picture drawn.
#[test]
fn m40_a_local_image_previews_as_before() {
    let mut fx = local();
    let bytes = noisy_png(300, 200);
    let abs = fx.file("here.png", &bytes);
    let mut p = fx.preview(&abs);
    assert!(p.card().is_none(), "{}", card_why(&p));
    assert!(p.stream().is_none(), "no stream for a local file");
    let reads = crate::gui::browser::prepare::local_reads(Path::new(&abs));
    assert_eq!(
        reads.iter().map(|r| r.1).sum::<u64>(),
        bytes.len() as u64,
        "read whole in place before it shows: {reads:?}"
    );
    let mut drv = Driver::new(600.0, 400.0);
    shown(&mut drv, &mut Host(&mut p.embedded.window));
    assert_eq!(drv.pictures().len(), 1, "the picture");
    assert!(fx.cache_files().is_empty(), "{:?}", fx.cache_files().keys());
}

/// M40, the hand-over (02 §4.4): Enter while the preview reads hands its live window over — the
/// same window, its way to the hex window with it — the picture it drew on screen in the next
/// pass, and the read goes on in the viewer to the end: over preview and viewer no byte range is
/// asked twice, the file crosses once, on the one session, and nothing reaches the cache.
#[test]
fn m40_enter_during_the_read_hands_the_live_window_over() {
    let Some(mut fx) = remote() else { return };
    let bytes = fixtures::png(1500, 1000, false);
    let size = bytes.len() as u64;
    let abs = fx.file("rows.png", &bytes);
    fx.counts.serve_below(quarter(size));
    let mut p = fx.preview(&abs);
    assert!(p.card().is_none(), "{}", card_why(&p));
    let previewed = address(p.embedded.window.as_ref());
    let mut drv = Driver::new(700.0, 500.0);
    let at_enter = first_picture(&fx, &mut drv, &mut p);
    assert!(
        at_enter < size,
        "Enter comes during the read, a picture on screen: {at_enter} of {size} fetched"
    );
    let mut handed = p.hand_over().ok().expect("the live window, handed over");
    assert_eq!(
        address(handed.embedded.window.as_ref()),
        previewed,
        "the preview's own window"
    );
    assert!(handed.switch.is_some(), "its way to the hex window");
    assert!(
        handed.shared.stream.is_some(),
        "its stream, for the other views"
    );
    let mut win = Host(&mut handed.embedded.window);
    drv.idle(&mut win, 1);
    assert!(
        !drv.pictures().is_empty(),
        "the picture drawn before Enter, in the next pass"
    );
    fx.counts.serve_all();
    passes(&mut drv, &mut win, "the image, whole", |d| {
        d.texts()
            .iter()
            .any(|(_, _, t)| t.contains("1500×1000 PNG"))
    });
    assert_eq!(
        assert_read_once(&stream_reads(&fx, &abs)),
        size,
        "every byte asked for once, preview and viewer together"
    );
    assert_eq!(
        fx.counts.streamed.load(Ordering::Relaxed),
        size,
        "the file crossed once"
    );
    assert_eq!(fx.sessions.load(Ordering::SeqCst), 1, "one session");
    assert_eq!(whole_reads(&fx), Vec::<String>::new());
    assert!(fx.cache_files().is_empty(), "{:?}", fx.cache_files().keys());
}

/// M40, 02 §4.4: a preview dropped in the middle of its window's read (the bar moved on, the
/// display committed) asks its stream nothing more: its loader is woken and stops at once —
/// while the link still holds the next reply, so nothing it was sent decides it — and nothing
/// is asked after that; the stream gives the window's preview session back for the next
/// preview.
#[test]
fn m40_a_preview_dropped_mid_read_asks_nothing_more() {
    let Some(mut fx) = remote() else { return };
    let bytes = fixtures::png(1500, 1000, false);
    let size = bytes.len() as u64;
    let abs = fx.file("rows.png", &bytes);
    fx.counts.serve_below(quarter(size));
    let mut p = fx.preview(&abs);
    let mut drv = Driver::new(600.0, 500.0);
    let fetched = first_picture(&fx, &mut drv, &mut p);
    assert!(fetched < size, "mid-read: {fetched} of {size}");
    let sent = fx.counts.ranged.lock().unwrap().len();
    drop(p);
    let title = format!("box:{abs}");
    wait_for("the loader to stop", || {
        crate::gui::image::loader_stopped(&title)
    });
    fx.counts.serve_all();
    let given = format!("into_connection {abs}");
    wait_for(&given, || fx.counts.ops().contains(&given));
    let after = asked_since(&fx, &abs, sent);
    assert!(
        after <= STEP,
        "{after} bytes asked after the preview was dropped"
    );
    assert!(
        fx.counts.streamed.load(Ordering::Relaxed) < size,
        "the read stopped short of the end"
    );
    let next = fx.file("next.txt", b"the next preview\n");
    assert!(fx.preview(&next).card().is_none());
    assert_eq!(fx.sessions.load(Ordering::SeqCst), 1, "one preview session");
    assert_eq!(fx.counts.peak.load(Ordering::SeqCst), 1);
}

/// M40, 02 §4.2: a remote `.png` its streamed window cannot show — no picture at all, or one
/// whose rows are cut short — is its info card, the window's reason its last line, the kind by
/// its name: the window it is drawn in is never closed, and the card is not handed over.
#[test]
fn m40_a_remote_image_the_window_cannot_show_is_its_card() {
    let Some(mut fx) = remote() else { return };
    let mut cut = fixtures::png(64, 64, false);
    cut.truncate(cut.len() - 6000);
    let cases = [
        (
            "noise.png",
            vec![7u8; 200 << 10],
            "not an image format sopen can read",
        ),
        ("cut.png", cut, ""),
    ];
    for (name, bytes, why) in cases {
        let abs = fx.file(name, &bytes);
        let mut p = fx.preview(&abs);
        let mut drv = Driver::new(500.0, 400.0);
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !p.failed_to_card() && p.card().is_none() {
            assert!(std::time::Instant::now() < deadline, "{name}: no card");
            drv.idle(&mut Host(&mut p.embedded.window), 1);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!drv.closed(), "{name}: the window it is drawn in stays");
        let card = p.card().expect("its card").clone();
        assert!(
            !card.why.is_empty() && card.why.contains(why),
            "{name}: {}",
            card.why
        );
        assert_eq!(card.kind, Some(Kind::Image), "{name}");
        assert_eq!(card.size, Some(bytes.len() as u64), "{name}");
        assert!(p.hand_over().is_err(), "{name}: a card is not handed over");
        let given = format!("into_connection {abs}");
        wait_for(&given, || fx.counts.ops().contains(&given));
    }
    assert_eq!(fx.sessions.load(Ordering::SeqCst), 1, "one preview session");
}

/// M40, P4 for streamed images: twenty quick moves over remote images — each cancelled at once,
/// dropped mid-read, or dropped once whole — use the window's one preview session (each stream
/// gives it back), never two at once, and leave nothing on disk.
#[test]
fn m40_twenty_quick_moves_over_streamed_images_use_one_session() {
    let Some(mut fx) = remote() else { return };
    let picture = fixtures::png(400, 300, false);
    let names: Vec<String> = (0..20)
        .map(|i| fx.file(&format!("f{i:02}.png"), &picture))
        .collect();
    let mut drv = Driver::new(500.0, 400.0);
    for (i, abs) in names.iter().enumerate() {
        let cancel = AtomicBool::new(i % 3 == 0);
        let result = fx.preview_with(abs, &Budget::preview(), &cancel);
        match i % 3 {
            0 => assert!(
                result.as_ref().is_err_and(crate::remote::is_cancelled),
                "move {i}: {:?}",
                result.as_ref().err()
            ),
            1 => {
                let mut p = result.expect("a preview");
                drv.idle(&mut Host(&mut p.embedded.window), 2);
            }
            _ => {
                let mut p = result.expect("a preview");
                shown(&mut drv, &mut Host(&mut p.embedded.window));
                assert_eq!(drv.pictures().len(), 1, "move {i}: the picture");
            }
        }
    }
    assert_eq!(fx.sessions.load(Ordering::SeqCst), 1, "one preview session");
    assert_eq!(
        fx.counts.peak.load(Ordering::SeqCst),
        1,
        "never two at once"
    );
    assert_eq!(whole_reads(&fx), Vec::<String>::new());
    assert!(fx.cache_files().is_empty(), "{:?}", fx.cache_files().keys());
}
