//! TP-1's kitty rows (10 §14) and kitty's encoder and drawer (10 §8, TP-kitty): the pick from the
//! query's answer, `HC_TERMINAL_ID` and the owner's setting; the cell's size; a picture's exact
//! bytes, its chunks and its zlib; what a frame sends, places and deletes.

use super::*;
use std::io::Read as _;

fn set(pictures: Pictures, from: From) -> Option<Pick> {
    Some(Pick { pictures, from })
}

/// TP-1 (kitty's rows): kitty's `OK` → kitty; no answer → none; `HC_TERMINAL_ID` with no answer
/// → none, with `OK` → kitty (its `OK` is taken as any terminal's, 10 §8); `SOPEN_PICTURES` or
/// the config overrides each. The help's line says which and why.
#[test]
fn tp1_the_pick_from_the_answer_herdr_and_the_setting() {
    let kitty = |p: Pick| p.pictures == Pictures::Kitty;
    assert!(kitty(pick(true, false, None)), "OK → kitty");
    assert!(!kitty(pick(false, false, None)), "no answer → none");
    assert!(
        !kitty(pick(false, true, None)),
        "HC_TERMINAL_ID, no answer → none"
    );
    assert!(
        kitty(pick(true, true, None)),
        "HC_TERMINAL_ID with OK → kitty"
    );
    for (ok, herdr) in [(true, false), (false, false), (false, true), (true, true)] {
        for (word, pictures) in [("kitty", Pictures::Kitty), ("none", Pictures::None)] {
            let by_env = setting(Some(word), Some(Pictures::None)).unwrap();
            let got = pick(ok, herdr, by_env);
            assert_eq!(
                got.pictures, pictures,
                "SOPEN_PICTURES={word} over ({ok}, {herdr})"
            );
            assert_eq!(got.from, From::Variable);
            let by_config = setting(None, Some(pictures)).unwrap();
            let got = pick(ok, herdr, by_config);
            assert_eq!(
                got.pictures, pictures,
                "pictures = {word} over ({ok}, {herdr})"
            );
            assert_eq!(got.from, From::Config);
        }
    }
    assert_eq!(pick(true, false, None).line(), "pictures: kitty (answered)");
    assert_eq!(
        pick(false, false, None).line(),
        "pictures: none (no answer)"
    );
    assert_eq!(
        pick(false, true, None).line(),
        "pictures: none (no answer; HC_TERMINAL_ID is set)"
    );
    assert_eq!(
        pick(true, true, None).line(),
        "pictures: kitty (answered; HC_TERMINAL_ID is set)"
    );
    assert_eq!(
        pick(false, false, set(Pictures::Kitty, From::Variable)).line(),
        "pictures: kitty (SOPEN_PICTURES)"
    );
    assert_eq!(
        pick(true, false, set(Pictures::None, From::Config)).line(),
        "pictures: none (the config's pictures)"
    );
}

/// `SOPEN_PICTURES` over the config; empty is unset; any value but `kitty` and `none` is an
/// error naming it.
#[test]
fn tp1_sopen_pictures_overrides_the_config_and_refuses_what_it_does_not_know() {
    assert_eq!(setting(None, None).unwrap(), None);
    assert_eq!(setting(Some(""), None).unwrap(), None);
    assert_eq!(
        setting(Some(""), Some(Pictures::Kitty)).unwrap(),
        set(Pictures::Kitty, From::Config)
    );
    assert_eq!(
        setting(Some("none"), Some(Pictures::Kitty)).unwrap(),
        set(Pictures::None, From::Variable)
    );
    for bad in ["sixel", "Kitty", "blocks", "iterm2", "1"] {
        let e = setting(Some(bad), Some(Pictures::Kitty))
            .unwrap_err()
            .to_string();
        assert_eq!(
            e,
            format!("SOPEN_PICTURES must be kitty or none (got '{bad}')")
        );
    }
}

/// The cell's size: the answer to `CSI 16 t`; else the window size's pixels over its cells when
/// none is zero; else 8×16.
#[test]
fn tp1_the_cells_size_from_the_answer_the_winsize_or_8_by_16() {
    assert_eq!(
        cell_size(Some((14, 25)), Some([100, 30, 900, 600])),
        (14, 25)
    );
    assert_eq!(cell_size(None, Some([100, 30, 900, 600])), (9, 20));
    assert_eq!(cell_size(Some((0, 25)), Some([100, 30, 900, 600])), (9, 20));
    assert_eq!(cell_size(None, Some([100, 30, 0, 0])), (8, 16));
    assert_eq!(cell_size(None, Some([0, 0, 900, 600])), (8, 16));
    assert_eq!(cell_size(None, None), (8, 16));
    // After a resize the window size's pixels come first (review round 1).
    assert_eq!(
        resized_cell_size(Some((14, 25)), Some([100, 30, 1600, 960])),
        (16, 32)
    );
    assert_eq!(
        resized_cell_size(Some((14, 25)), Some([100, 30, 0, 0])),
        (14, 25)
    );
    assert_eq!(resized_cell_size(None, Some([100, 30, 0, 0])), (8, 16));
    assert_eq!(resized_cell_size(None, None), (8, 16));
}

/// A 3×2 picture of the four corners' colours (and two more).
fn three_by_two() -> RgbaImage {
    RgbaImage::from_fn(3, 2, |x, y| {
        image::Rgba([(x * 100) as u8, (y * 200) as u8, (x + y) as u8 * 40, 255])
    })
}

/// The payload of `bytes` (every chunk's, in order) decoded: base64, then zlib.
fn unpacked(bytes: &str) -> Vec<u8> {
    let payload: String = (bytes.split("\x1b_G").skip(1))
        .map(|c| c.split_once(';').map_or("", |(_, rest)| rest))
        .map(|p| p.trim_end_matches("\x1b\\"))
        .collect();
    let packed = unbase64(&payload);
    let mut raw = vec![];
    flate2::read::ZlibDecoder::new(&packed[..])
        .read_to_end(&mut raw)
        .expect("zlib");
    raw
}

fn unbase64(text: &str) -> Vec<u8> {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = vec![];
    let digits: Vec<u32> = (text.bytes())
        .filter(|&b| b != b'=')
        .map(|b| ABC.iter().position(|&a| a == b).expect("base64") as u32)
        .collect();
    for chunk in digits.chunks(4) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0, |n, (i, d)| n | d << (18 - 6 * i));
        for k in 0..chunk.len().saturating_sub(1) {
            out.push((n >> (16 - 8 * k)) as u8);
        }
    }
    out
}

/// The encoder's exact bytes for a 3×2 picture (golden): one chunk, `a=t,f=32,s=3,v=2,o=z,i=7,
/// q=2,m=0`, its payload the picture's RGBA through zlib and base64 — decoded back, the pixels
/// (the payload checked apart from this code too: python3's `zlib.decompress` of it is the 24
/// bytes, 2026-12-01).
#[test]
fn tp_kitty_a_3_by_2_picture_is_these_bytes() {
    let picture = three_by_two();
    let sent = transmit(7, &picture);
    assert_eq!(
        sent,
        "\x1b_Ga=t,f=32,s=3,v=2,o=z,i=7,q=2,m=0;eAFjYGD4n8Kg8f8EQ8B/hhMa/1NOBPw/caLiPwB4XgwT\x1b\\"
    );
    assert_eq!(
        unpacked(&sent),
        picture.as_raw().as_slice(),
        "o=z round-trips"
    );
}

/// A picture whose payload is past 4096 base64 bytes goes in chunks of exactly 4096 but the
/// last: the first with the keys and `m=1`, the others `m=1` and `q=2` alone, the last `m=0` and
/// `q=2` — every chunk answers nothing (review round 1: a terminal may answer each) — and the
/// payload, joined and decoded, is the picture.
#[test]
fn tp_kitty_a_large_picture_goes_in_chunks_of_4096() {
    // Noise compresses badly: the payload is several chunks.
    let mut seed = 0x2545_f491_u32;
    let picture = RgbaImage::from_fn(64, 64, |_, _| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        image::Rgba(seed.to_le_bytes())
    });
    let sent = transmit(9, &picture);
    let chunks: Vec<&str> = sent.split("\x1b_G").skip(1).collect();
    assert!(chunks.len() > 2, "{} chunks", chunks.len());
    let last = chunks.len() - 1;
    for (k, chunk) in chunks.iter().enumerate() {
        let (keys, payload) = chunk.trim_end_matches("\x1b\\").split_once(';').unwrap();
        match k {
            0 => assert_eq!(keys, "a=t,f=32,s=64,v=64,o=z,i=9,q=2,m=1"),
            k if k == last => assert_eq!(keys, "m=0,q=2"),
            _ => assert_eq!(keys, "m=1,q=2"),
        }
        if k < last {
            assert_eq!(payload.len(), CHUNK, "chunk {k}");
        } else {
            assert!(payload.len() <= CHUNK && !payload.is_empty());
        }
    }
    assert_eq!(unpacked(&sent), picture.as_raw().as_slice());
}

/// What a picture is sent at (review round 1): the region's pixels when the picture is as large
/// or larger; a smaller one at its own size along the side it fills, the region's shape kept.
#[test]
fn tp_kitty_a_picture_is_sent_at_no_more_than_its_own_size() {
    assert_eq!(sent_size((3, 2), (200, 200)), (3, 3));
    assert_eq!(sent_size((100, 50), (200, 200)), (100, 100));
    assert_eq!(
        sent_size((200, 100), (200, 200)),
        (200, 200),
        "it fills one side: the region"
    );
    assert_eq!(sent_size((800, 400), (200, 200)), (200, 200));
    // The 2170 × 1100 view of a 320 × 200 picture (kitty, 2026-12-01): 395 × 200.
    assert_eq!(sent_size((320, 200), (2170, 1100)), (395, 200));
}

/// A picture is scaled into its region's pixels with its aspect kept, centred on black, every
/// pixel opaque: a 4×2 into 8×8 is 8×4 rows 2–5, black above and below; a transparent pixel is
/// the black under it.
#[test]
fn tp_kitty_a_picture_is_fitted_centred_and_opaque() {
    let red = RgbaImage::from_pixel(4, 2, image::Rgba([255, 0, 0, 255]));
    let out = fitted(&red, 8, 8);
    assert_eq!(out.dimensions(), (8, 8));
    for (x, y, p) in out.enumerate_pixels() {
        let want = match (2..6).contains(&y) {
            true => [255, 0, 0, 255],
            false => [0, 0, 0, 255],
        };
        assert_eq!(p.0, want, "({x},{y})");
    }
    let clear = RgbaImage::from_pixel(2, 2, image::Rgba([255, 255, 255, 0]));
    assert!(fitted(&clear, 4, 4).pixels().all(|p| p.0 == [0, 0, 0, 255]));
}

fn picture(key: u64) -> Picture {
    Picture {
        key,
        pixels: std::sync::Arc::new(three_by_two()),
    }
}

fn shown(key: u64, at: Cells, whole: bool) -> Shown {
    Shown {
        picture: picture(key),
        at,
        whole,
    }
}

/// The actions of `bytes`' commands, in order: `t` a transmit (its first chunk), `p` a place,
/// `d` / `D` a delete of a placement / an image, `A` all.
fn actions(bytes: &str) -> Vec<String> {
    (bytes.split("\x1b_G").skip(1))
        .filter_map(|c| {
            let keys = c.split([';', '\x1b']).next().unwrap_or("");
            let get = |k: &str| {
                (keys.split(','))
                    .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
                    .map(str::to_string)
            };
            let i = get("i").unwrap_or_default();
            match (get("a").as_deref(), get("d").as_deref()) {
                (Some("t"), _) => Some(format!("t{i}")),
                (Some("p"), _) => Some(format!("p{i}")),
                (Some("d"), Some("i")) => Some(format!("d{i}")),
                (Some("d"), Some("I")) => Some(format!("D{i}")),
                (Some("d"), Some("A")) => Some("A".to_string()),
                _ => None,
            }
        })
        .collect()
}

/// The drawer's frames (10 §8): a region → one transmit and one place; the same again → nothing;
/// covered → a delete of its placement before the cells; uncovered → a place, no transmit;
/// moved → a place at its new cell; another size → the old freed, the new sent; gone → freed;
/// leaving → every picture deleted.
#[test]
fn tp_kitty_a_picture_is_sent_once_placed_when_it_moves_and_deleted_when_covered_or_gone() {
    let mut k = Kitty::new((10, 20));
    let at = Cells::new(4, 3, 20, 10);
    let (before, after) = k.frame(&[shown(1, at, true)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec![], vec!["t1".into(), "p1".into()])
    );
    // A 3 × 2 picture for 200 × 200 pixels of cells: sent at no more than its own size, its
    // margins kept — 3 × 3 — and placed over all the cells, which the terminal scales it to
    // (review round 1).
    assert!(
        after.contains("s=3,v=3,"),
        "at most its own size: {after:?}"
    );
    assert!(
        after.contains("\x1b[4;5H\x1b_Ga=p,i=1,p=1,c=20,r=10,C=1,q=2\x1b\\"),
        "{after:?}"
    );
    assert_eq!(
        k.frame(&[shown(1, at, true)]),
        (String::new(), String::new()),
        "no change"
    );
    let (before, after) = k.frame(&[shown(1, at, false)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec!["d1".into()], vec![])
    );
    assert!(
        before.contains("a=d,d=i,i=1,p=1"),
        "the placement, its data kept"
    );
    let (before, after) = k.frame(&[shown(1, at, true)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec![], vec!["p1".into()])
    );
    let moved = Cells::new(4, 5, 20, 10);
    let (before, after) = k.frame(&[shown(1, moved, true)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec![], vec!["p1".into()])
    );
    assert!(after.starts_with("\x1b[6;5H"), "at its new cell: {after:?}");
    let wider = Cells::new(4, 5, 30, 10);
    let (before, after) = k.frame(&[shown(1, wider, true)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec!["D1".into()], vec!["t2".into(), "p2".into()])
    );
    let (before, after) = k.frame(&[]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec!["D2".into()], vec![])
    );
    // A region not whole is not sent until it is: only the first is.
    let (_, after) = k.frame(&[shown(1, at, true), shown(2, moved, false)]);
    assert_eq!(actions(&after), ["t3", "p3"]);
    assert_eq!(actions(&k.leave()), ["D3", "A"]);
    assert_eq!(k.frame(&[]), (String::new(), String::new()), "nothing left");
}

/// Two regions of one picture at one size are one image, two placements.
#[test]
fn tp_kitty_two_regions_of_one_picture_are_two_placements_of_one_image() {
    let mut k = Kitty::new((8, 16));
    let (a, b) = (Cells::new(0, 0, 5, 5), Cells::new(10, 0, 5, 5));
    let (_, after) = k.frame(&[shown(1, a, true), shown(1, b, true)]);
    assert_eq!(actions(&after), ["t1", "p1", "p1"]);
    assert!(
        after.contains("p=1,") && after.contains("p=2,"),
        "{after:?}"
    );
    let (before, _) = k.frame(&[shown(1, a, true), shown(1, b, false)]);
    assert!(before.contains("a=d,d=i,i=1,p=2"), "{before:?}");
}
