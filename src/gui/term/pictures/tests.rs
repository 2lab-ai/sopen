//! TP-1 (10 §14) and the encoders and drawers (10 §8): the pick from the start's answers, the
//! environment, `HC_TERMINAL_ID` and the owner's setting; the cell's size; kitty's exact bytes,
//! its chunks and its zlib, and what a frame sends, places and deletes (TP-kitty); half blocks'
//! cells, sixel's bytes decoded back, iTerm2's OSC and its PNG, and what a frame of the
//! cell-reprinted protocols sends and has reprinted (X7-draw2).

use super::*;
use std::io::Read as _;

mod draw2;

fn set(pictures: Pictures, from: From) -> Option<Pick> {
    Some(Pick { pictures, from })
}

/// The answers of a terminal that answered kitty's query `OK` (`ok`) and nothing else of
/// pictures, its cell's size known.
fn kitty_ok(ok: bool) -> Answers {
    Answers {
        kitty: ok,
        cell: Some((8, 16)),
        ..Answers::default()
    }
}

/// No environment step: no `TERM`, `TERM_PROGRAM` or `TMUX`; `HC_TERMINAL_ID` when `herdr`.
fn bare(herdr: bool) -> Env {
    Env {
        herdr,
        ..Env::default()
    }
}

/// TP-1 (kitty's rows, as TP-kitty built them): kitty's `OK` → kitty, with `HC_TERMINAL_ID` too
/// (its `OK` is taken as any terminal's, 10 §8); no answer → half blocks (X7-draw2: none before);
/// `SOPEN_PICTURES` or the config overrides each, every word. The help's line says which and why.
#[test]
fn tp1_the_pick_from_the_answer_herdr_and_the_setting() {
    let kitty = |p: Pick| p.pictures == Pictures::Kitty;
    assert!(
        kitty(pick(kitty_ok(true), &bare(false), None)),
        "OK → kitty"
    );
    assert_eq!(
        pick(kitty_ok(false), &bare(false), None).pictures,
        Pictures::Blocks,
        "no answer → half blocks"
    );
    assert_eq!(
        pick(kitty_ok(false), &bare(true), None).pictures,
        Pictures::Blocks,
        "HC_TERMINAL_ID, no answer → half blocks"
    );
    assert!(
        kitty(pick(kitty_ok(true), &bare(true), None)),
        "HC_TERMINAL_ID with OK → kitty"
    );
    for (ok, herdr) in [(true, false), (false, false), (false, true), (true, true)] {
        for pictures in Pictures::ALL {
            let word = pictures.word();
            let by_env = setting(Some(word), Some(Pictures::None)).unwrap();
            let got = pick(kitty_ok(ok), &bare(herdr), by_env);
            assert_eq!(
                got.pictures, pictures,
                "SOPEN_PICTURES={word} over ({ok}, {herdr})"
            );
            assert_eq!(got.from, From::Variable);
            let by_config = setting(None, Some(pictures)).unwrap();
            let got = pick(kitty_ok(ok), &bare(herdr), by_config);
            assert_eq!(
                got.pictures, pictures,
                "pictures = {word} over ({ok}, {herdr})"
            );
            assert_eq!(got.from, From::Config);
        }
    }
    let line = |a: Answers, herdr: bool| pick(a, &bare(herdr), None).line();
    assert_eq!(line(kitty_ok(true), false), "pictures: kitty (answered)");
    assert_eq!(line(kitty_ok(false), false), "pictures: blocks (no answer)");
    assert_eq!(
        line(kitty_ok(false), true),
        "pictures: blocks (no answer; HC_TERMINAL_ID is set)"
    );
    assert_eq!(
        line(kitty_ok(true), true),
        "pictures: kitty (answered; HC_TERMINAL_ID is set)"
    );
    assert_eq!(
        pick(
            kitty_ok(false),
            &bare(false),
            set(Pictures::Kitty, From::Variable)
        )
        .line(),
        "pictures: kitty (SOPEN_PICTURES)"
    );
    assert_eq!(
        pick(
            kitty_ok(true),
            &bare(false),
            set(Pictures::None, From::Config)
        )
        .line(),
        "pictures: none (the config's pictures)"
    );
}

/// TP-1's whole table (10 §8, X7-draw2): each query's answer, then the environment, then half
/// blocks — with the help's line for each. kitty's `OK` wins over every other answer; iTerm2's
/// `ReportCellSize`, or XTVERSION naming iTerm2 or WezTerm, → iterm2; then a multiplexer
/// (XTVERSION's `tmux`, `TMUX`, a `TERM` of `tmux…` or `screen…`), which answers DA1 for itself —
/// its `4` is not the screen's, nor is the `TERM_PROGRAM` it inherited — → half blocks; DA1's `4`
/// → sixel, only with the cell's size known (a sixel is drawn pixel for pixel); `HC_TERMINAL_ID`
/// leaves the environment out (herdr's `TERM_PROGRAM` says ghostty); `TERM_PROGRAM` `iTerm.app`
/// / `WezTerm` → iterm2, `TERM` `xterm-kitty` → kitty; else half blocks. The answers are the ones
/// measured (2026-12-01): WezTerm 20240203's and tmux 3.7b's.
#[test]
fn tp1_the_whole_pick_table() {
    let answered = |s: &str| answers_of(s.as_bytes());
    // WezTerm 20240203 in a window laid out (its own reply, measured): kitty's OK among all.
    let wezterm = answered(
        "\x1b[1;2R\x1b_Gi=31;OK\x1b\\\x1b[6;37;17t\x1bP>|WezTerm 20240203-110809-5046fc22\x1b\\\
         \x1b]1337;ReportCellSize=18.5;8.5;2.0\x1b\\\x1b[?65;4;6;18;22c",
    );
    assert_eq!(
        wezterm,
        Answers {
            kitty: true,
            sixel: true,
            cell_report: true,
            version: Some(Version::WezTerm),
            cell: Some((17, 37)),
            reported: Some((17, 37)),
            window: None,
        }
    );
    // tmux 3.7b, no terminal attached (measured): DA1's 4 and its own name.
    let tmux = answered("\x1b[1;2R\x1b[6;32;16t\x1bP>|tmux 3.7b\x1b\\\x1b[?1;2;4c");
    assert_eq!(
        (tmux.sixel, tmux.version, tmux.kitty),
        (true, Some(Version::Tmux), false)
    );
    let env = |term: Option<&str>, program: Option<&str>| Env {
        term: term.map(str::to_string),
        term_program: program.map(str::to_string),
        ..Env::default()
    };
    let none = Env::default();
    let wezterm_no_kitty = Answers {
        kitty: false,
        ..wezterm
    };
    let no_report = Answers {
        cell_report: false,
        version: None,
        ..wezterm_no_kitty
    };
    let no_size = Answers {
        cell: None,
        reported: None,
        ..no_report
    };
    let iterm2_by_name = Answers {
        cell_report: false,
        version: Some(Version::Iterm2),
        ..wezterm_no_kitty
    };
    let only_da1 = answered("\x1b[?62;22c");
    let vt132 = answered("\x1b[?4;6c");
    let rows: Vec<(Answers, Env, &str)> = vec![
        (wezterm, none.clone(), "pictures: kitty (answered)"),
        (
            wezterm_no_kitty,
            none.clone(),
            "pictures: iterm2 (ReportCellSize answered)",
        ),
        (
            iterm2_by_name,
            none.clone(),
            "pictures: iterm2 (XTVERSION says iTerm2)",
        ),
        (
            Answers {
                cell_report: false,
                ..wezterm_no_kitty
            },
            none.clone(),
            "pictures: iterm2 (XTVERSION says WezTerm)",
        ),
        (no_report, none.clone(), "pictures: sixel (DA1 says 4)"),
        (
            no_size,
            none.clone(),
            "pictures: blocks (DA1 says 4, the cell's size unknown)",
        ),
        (
            tmux,
            none.clone(),
            "pictures: blocks (a multiplexer: XTVERSION says tmux)",
        ),
        (
            no_report,
            Env {
                tmux: true,
                ..Env::default()
            },
            "pictures: blocks (a multiplexer: TMUX is set)",
        ),
        (
            no_report,
            env(Some("screen.xterm-256color"), Some("iTerm.app")),
            "pictures: blocks (a multiplexer: TERM=screen*)",
        ),
        (
            only_da1,
            env(Some("xterm-256color"), Some("iTerm.app")),
            "pictures: iterm2 (TERM_PROGRAM=iTerm.app)",
        ),
        (
            only_da1,
            env(None, Some("WezTerm")),
            "pictures: iterm2 (TERM_PROGRAM=WezTerm)",
        ),
        (
            only_da1,
            env(Some("xterm-kitty"), None),
            "pictures: kitty (TERM=xterm-kitty)",
        ),
        (
            only_da1,
            env(Some("xterm-256color"), Some("Apple_Terminal")),
            "pictures: blocks (no answer)",
        ),
        (
            Answers::default(),
            none.clone(),
            "pictures: blocks (no answer)",
        ),
        // DA1's first number is the class, never an attribute: a VT132's `4;6` is no sixel.
        (vt132, none.clone(), "pictures: blocks (no answer)"),
        // herdr: the environment is not read; its own answers are.
        (
            only_da1,
            Env {
                herdr: true,
                ..env(Some("xterm-256color"), Some("ghostty"))
            },
            "pictures: blocks (no answer; HC_TERMINAL_ID is set)",
        ),
        (
            only_da1,
            Env {
                herdr: true,
                ..env(Some("xterm-kitty"), Some("WezTerm"))
            },
            "pictures: blocks (no answer; HC_TERMINAL_ID is set)",
        ),
        (
            no_report,
            Env {
                herdr: true,
                ..Env::default()
            },
            "pictures: sixel (DA1 says 4; HC_TERMINAL_ID is set)",
        ),
    ];
    for (a, env, want) in rows {
        assert_eq!(pick(a, &env, None).line(), want, "{a:?} {env:?}");
    }
}

/// `SOPEN_PICTURES` over the config; empty is unset; every word of `pictures` is taken; any
/// other value is an error naming it and the five.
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
    for p in Pictures::ALL {
        assert_eq!(
            setting(Some(p.word()), Some(Pictures::Kitty)).unwrap(),
            set(p, From::Variable)
        );
    }
    for bad in ["Kitty", "half", "iTerm2", "1"] {
        let e = setting(Some(bad), Some(Pictures::Kitty))
            .unwrap_err()
            .to_string();
        assert_eq!(
            e,
            format!("SOPEN_PICTURES must be kitty, iterm2, sixel, blocks or none (got '{bad}')")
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
        "\x1b_Ga=t,f=32,s=3,v=2,o=z,i=7,q=2,m=0;eJxjYGD4n8Kg8f8EQ8B/hhMa/1NOBPw/caLiPwB4XgwT\x1b\\"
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

/// What a picture is sent at: the region's pixels when the picture is as large or larger; a
/// smaller one at its whole factor of its own size, nearest neighbour, on a canvas of the region's
/// shape at that scale — the terminal stretches it by the rest, less than 2 (review round 2;
/// round 1 sent its own size, padded unevenly).
#[test]
fn tp_kitty_a_picture_is_sent_at_its_whole_factor_at_most() {
    let px = |w, h| RgbaImage::from_pixel(w, h, image::Rgba([9, 9, 9, 255]));
    let sent = |own: (u32, u32), w, h| fitted(&px(own.0, own.1), w, h).dimensions();
    // 3 × 2 in 200 × 200: fit 66.7, k 66 — 198 × 132 on a 198 × 198 canvas.
    assert_eq!(sent((3, 2), 200, 200), (198, 198));
    // 100 × 50: k 2, its own fill.
    assert_eq!(sent((100, 50), 200, 200), (200, 200));
    assert_eq!(
        sent((200, 100), 200, 200),
        (200, 200),
        "it fills one side: the region"
    );
    assert_eq!(sent((800, 400), 200, 200), (200, 200), "larger: the region");
    // The 2170 × 1100 view of a 320 × 200 picture (kitty, 2026-12-01): k 5, 1600 × 1000 on a
    // 1972 × 1000 canvas.
    assert_eq!(sent((320, 200), 2170, 1100), (1972, 1000));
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
        kind: Kind::Picture,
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
    // A 3 × 2 picture for 200 × 200 pixels of cells: sent at its whole factor 66 by nearest
    // neighbour on a 198 × 198 canvas, and placed over all the cells, which the terminal
    // stretches it to (review rounds 1 and 2).
    assert!(
        after.contains("s=198,v=198,"),
        "its whole factor: {after:?}"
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

/// What the terminal shows of one picture drawn by `Kitty::frame` alone in cells `at` with cells
/// of `cell` pixels: the rendered content's bounds on screen, in pixels from the region's corner
/// (left, top, right, bottom) — read back from the transmit's size and payload (the picture's
/// own pixels told from the black padding around them), the place's `c` / `r` and `X` / `Y`
/// (none: 0), and the cell's size, as kitty lays a placement over its `c` × `r` cells.
fn rendered(own: (u32, u32), at: Cells, cell: (u16, u16)) -> (f64, f64, f64, f64) {
    // Red where the picture is: the padding is the picture's black.
    let red = RgbaImage::from_pixel(own.0, own.1, image::Rgba([255, 0, 0, 255]));
    let mut k = Kitty::new(cell);
    let picture = Picture {
        key: 1,
        pixels: std::sync::Arc::new(red),
    };
    let (_, after) = k.frame(&[Shown {
        picture,
        at,
        whole: true,
        kind: Kind::Picture,
    }]);
    let first = after.split("\x1b_G").nth(1).expect("a transmit");
    let keys = first.split(';').next().unwrap();
    let get = |keys: &str, k: &str| -> Option<f64> {
        (keys.split(','))
            .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
            .map(|v| v.parse().unwrap())
    };
    let (s, v) = (get(keys, "s").unwrap(), get(keys, "v").unwrap());
    // The transmit's chunks, before the cursor's move to the place.
    let sent = &after[..after.find("\x1b[").expect("the cursor moved to the place")];
    let raw = unpacked(sent);
    assert_eq!(raw.len() as f64, s * v * 4.0, "the payload is s × v RGBA");
    let place = after
        .split("\x1b_G")
        .find(|c| c.starts_with("a=p"))
        .expect("a place");
    let place = place.trim_end_matches("\x1b\\");
    let (c, r) = (get(place, "c").unwrap(), get(place, "r").unwrap());
    let (x0, y0) = (
        get(place, "X").unwrap_or(0.0),
        get(place, "Y").unwrap_or(0.0),
    );
    let (shown_w, shown_h) = (c * f64::from(cell.0) - x0, r * f64::from(cell.1) - y0);
    let (sx, sy) = (shown_w / s, shown_h / v);
    let (w, h) = (s as usize, v as usize);
    let red_at = |x: usize, y: usize| raw[(y * w + x) * 4] == 255 && raw[(y * w + x) * 4 + 1] == 0;
    let cols: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| red_at(x, y))).collect();
    let rows: Vec<usize> = (0..h).filter(|&y| (0..w).any(|x| red_at(x, y))).collect();
    let (l, rgt) = (
        *cols.first().unwrap() as f64,
        *cols.last().unwrap() as f64 + 1.0,
    );
    let (t, b) = (
        *rows.first().unwrap() as f64,
        *rows.last().unwrap() as f64 + 1.0,
    );
    (x0 + l * sx, y0 + t * sy, x0 + rgt * sx, y0 + b * sy)
}

/// Review round 2: a picture drawn small in a large region, or large, is centred within ±1
/// screen pixel and keeps its aspect within 1 % — read from what is rendered (payload, padding,
/// `c` / `r`, `X` / `Y`, the cell's size), not from the transmitted size: a 2 × 1, a 16 × 16 and
/// a 320 × 200 picture in a square region (20 × 10 cells of 10 × 20) and a wide one (155 × 44
/// of 14 × 25, the 2170 × 1100 view of kitty's receipt).
#[test]
fn tp_kitty_the_rendered_picture_is_centred_and_keeps_its_aspect() {
    let regions = [
        (Cells::new(3, 2, 20, 10), (10, 20)),
        (Cells::new(1, 3, 155, 44), (14, 25)),
    ];
    for (at, cell) in regions {
        let (w, h) = (
            f64::from(at.width) * f64::from(cell.0),
            f64::from(at.height) * f64::from(cell.1),
        );
        for own in [(2, 1), (16, 16), (320, 200)] {
            let (l, t, r, b) = rendered(own, at, cell);
            let what = format!("{own:?} in {w}×{h}: ({l:.1}, {t:.1})–({r:.1}, {b:.1})");
            assert!(
                ((l + r) / 2.0 - w / 2.0).abs() <= 1.0,
                "centred across: {what}"
            );
            assert!(
                ((t + b) / 2.0 - h / 2.0).abs() <= 1.0,
                "centred down: {what}"
            );
            let fit = (w / f64::from(own.0)).min(h / f64::from(own.1));
            let (fw, fh) = (f64::from(own.0) * fit, f64::from(own.1) * fit);
            assert!(
                ((r - l) - fw).abs() <= 1.0 && ((b - t) - fh).abs() <= 1.0,
                "fitted: {what}"
            );
            let aspect = ((r - l) / (b - t)) / (f64::from(own.0) / f64::from(own.1));
            assert!(
                (aspect - 1.0).abs() <= 0.01,
                "its aspect: {what} ({aspect:.4})"
            );
        }
    }
}

/// Review round 2: a picture smaller than its region is sent upscaled by its whole factor
/// k = ⌊fit⌋ with nearest neighbour, as the window magnifies its texture — each source pixel a
/// k × k block of its own colour in the payload, nothing smoothed — and the terminal scales only
/// the rest, at least 1 and less than 2: a 16 × 16 picture in 2170 × 1100 pixels (fit 68.75) is
/// 1088 × 1088 of it, 68 a pixel.
#[test]
fn tp_kitty_a_small_picture_is_sent_nearest_upscaled_by_its_whole_factor() {
    let own = RgbaImage::from_fn(16, 16, |x, y| {
        image::Rgba([(x * 16) as u8, (y * 16) as u8, 7, 255])
    });
    let mut kitty = Kitty::new((14, 25));
    let picture = Picture {
        key: 1,
        pixels: std::sync::Arc::new(own.clone()),
    };
    let at = Cells::new(0, 0, 155, 44);
    let (_, after) = kitty.frame(&[Shown {
        picture,
        at,
        whole: true,
        kind: Kind::Picture,
    }]);
    let keys = after
        .split("\x1b_G")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let get = |k: &str| -> usize {
        (keys.split(','))
            .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
            .unwrap()
            .parse()
            .unwrap()
    };
    let (s, v) = (get("s"), get("v"));
    let raw = unpacked(&after[..after.find("\x1b[").unwrap()]);
    let px = |x: usize, y: usize| &raw[(y * s + x) * 4..(y * s + x) * 4 + 4];
    // The content's corner: the first pixel of the picture's own blue.
    let corner = (0..s * v).find(|&i| raw[i * 4 + 2] == 7).unwrap();
    let (ox, oy) = (corner % s, corner / s);
    let k = 68;
    for y in 0..16 {
        for x in 0..16 {
            let want = own.get_pixel(x as u32, y as u32).0;
            for (dx, dy) in [
                (0, 0),
                (k - 1, 0),
                (0, k - 1),
                (k - 1, k - 1),
                (k / 2, k / 3),
            ] {
                assert_eq!(
                    px(ox + x * k + dx, oy + y * k + dy),
                    want,
                    "source ({x},{y}) is a {k} × {k} block of its colour"
                );
            }
        }
    }
    // It fills the height (1088 of 1088); across, its margins are black and even.
    assert_eq!((oy, v), (0, 16 * k), "the height filled");
    assert_eq!(s - (ox + 16 * k), ox, "even margins across");
    assert_eq!(px(ox + 16 * k, 0), [0, 0, 0, 255], "black beside it");
    let rest = (155.0 * 14.0) / s as f64;
    assert!(
        (1.0..2.0).contains(&rest),
        "the terminal scales the rest: {rest}"
    );
}

// ---------------------------------------------------------------------------------------------
// X7-video: a video's frames through the drawers.

/// A video region's frame `key` at cells `at` (a 4 × 2 frame).
fn frame_at(key: u64, at: Cells, whole: bool) -> Shown {
    Shown {
        picture: Picture {
            key,
            pixels: std::sync::Arc::new(RgbaImage::from_pixel(4, 2, image::Rgba([9, 9, 9, 255]))),
        },
        at,
        whole,
        kind: Kind::Video,
    }
}

/// X7-video (10 §8, T8): a played minute — 1800 frames at 30 fps, each a new key on the same
/// cells — through `Kitty::frame` keeps one image alive after every frame (none left behind, so
/// none leaks), and each frame places the new one before it frees the last: nothing is freed
/// before the cells, the place comes before the free, so the terminal is never left with
/// neither (the stand-in between two frames). A frame covered by a cell layer has the last one
/// freed, the next not sent until it shows; leaving deletes it all.
#[test]
fn x7_video_a_played_minute_keeps_one_image_a_region_alive_and_places_before_it_frees() {
    let mut k = Kitty::new((8, 16));
    let at = Cells::new(1, 1, 20, 10);
    let mut alive = std::collections::BTreeSet::new();
    for n in 0..1800u64 {
        let (before, after) = k.frame(&[frame_at(n, at, true)]);
        assert_eq!(before, "", "frame {n}: nothing freed before its cells");
        let acts = actions(&after);
        let id = format!("{}", n + 1);
        let want: Vec<String> = match n {
            0 => vec![format!("t{id}"), format!("p{id}")],
            _ => vec![format!("t{id}"), format!("p{id}"), format!("D{n}")],
        };
        assert_eq!(
            acts, want,
            "frame {n}: sent, placed, then the last one freed"
        );
        for a in &acts {
            let (what, id) = a.split_at(1);
            match what {
                "t" => alive.insert(id.to_string()),
                "D" => alive.remove(id),
                _ => false,
            };
        }
        assert_eq!(alive.len(), 1, "frame {n}: one image alive: {alive:?}");
    }
    // Covered by a cell layer while it plays: the last frame's image freed before the cells (no
    // placement takes its cells), the covered one not sent; uncovered, the next one sent and
    // placed.
    let (before, after) = k.frame(&[frame_at(1800, at, false)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec!["D1800".into()], vec![])
    );
    let (before, after) = k.frame(&[frame_at(1801, at, true)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec![], vec!["t1801".into(), "p1801".into()])
    );
    assert_eq!(actions(&k.leave()), ["D1801", "A"]);
}

/// X7-video: a frame's free waits for the new placement only where that placement is at the very
/// same cells — a frame that moves (a resize, full screen) frees the last one before the cells,
/// as any picture that goes ([`tp_kitty_a_picture_is_sent_once_placed_when_it_moves_and_deleted_when_covered_or_gone`]).
#[test]
fn x7_video_a_frame_at_other_cells_frees_the_last_before_its_cells() {
    let mut k = Kitty::new((8, 16));
    let (at, full) = (Cells::new(1, 1, 20, 10), Cells::new(0, 0, 22, 12));
    k.frame(&[frame_at(1, at, true)]);
    let (before, after) = k.frame(&[frame_at(2, full, true)]);
    assert_eq!(
        (actions(&before), actions(&after)),
        (vec!["D1".into()], vec!["t2".into(), "p2".into()])
    );
}

/// X7-video: a video's frame is never magnified here — sent on a canvas of its region's shape at
/// its own scale, the terminal stretching it over the cells — and at zlib's fast level; a
/// picture's is magnified by its whole factor at the default level, as TP-kitty built it. A
/// 64 × 36 frame for 200 × 200 pixels of cells: 64 × 64, its rows 14–49 the frame; the picture
/// 192 × 192 (its factor 3). The pixels unpack to the frame.
#[test]
fn x7_video_a_frame_is_sent_unmagnified_at_zlibs_fast_level() {
    let frame = RgbaImage::from_pixel(64, 36, image::Rgba([200, 10, 30, 255]));
    let at = Cells::new(0, 0, 20, 10);
    let sent = |kind: Kind| {
        let mut k = Kitty::new((10, 20));
        let shown = Shown {
            picture: Picture {
                key: 1,
                pixels: std::sync::Arc::new(frame.clone()),
            },
            at,
            whole: true,
            kind,
        };
        k.frame(&[shown]).1
    };
    let video = sent(Kind::Video);
    assert!(video.contains("s=64,v=64,"), "{}", &video[..80]);
    let raw = unpacked(&video[..video.find("\x1b[").unwrap()]);
    let px = |x: usize, y: usize| raw[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4].to_vec();
    assert_eq!(px(10, 13), [0, 0, 0, 255], "black above it");
    assert_eq!(px(10, 14), [200, 10, 30, 255], "the frame");
    assert_eq!(px(10, 49), [200, 10, 30, 255], "the frame");
    assert_eq!(px(10, 50), [0, 0, 0, 255], "black below it");
    let picture = sent(Kind::Picture);
    assert!(picture.contains("s=192,v=192,"), "{}", &picture[..80]);
    // zlib's header: its FLG byte's top two bits are the level (RFC 1950: 0 fastest, 2 default).
    let level = |bytes: &str| {
        let first = bytes.split("\x1b_G").nth(1).unwrap();
        let payload = first.split_once(';').unwrap().1;
        unbase64(&payload[..8])[1] >> 6
    };
    assert_eq!((level(&video), level(&picture)), (0, 2));
}

/// X7-video, iTerm2 and sixel: a video's next frame written at the same cells is the last one's
/// delete — its cells are not printed first (that would show them between two frames); one at
/// other cells, or a frame gone, still has its cells printed again.
#[test]
fn x7_video_an_inline_frame_over_the_last_one_prints_nothing_under_it() {
    for protocol in [inline::Protocol::Iterm2, inline::Protocol::Sixel] {
        let mut d = inline::Inline::new(protocol, (8, 16));
        let at = Cells::new(1, 1, 6, 3);
        let first = [frame_at(1, at, true)];
        let plan = d.plan(&first, 30);
        assert!(!d.send(&first, &plan, &[], false).is_empty());
        let next = [frame_at(2, at, true)];
        let plan = d.plan(&next, 30);
        assert_eq!((plan.draw.clone(), plan.gone.clone()), (vec![0], vec![]));
        assert!(
            !d.send(&next, &plan, &[], false).is_empty(),
            "{protocol:?}: the next frame written"
        );
        let moved = [frame_at(3, Cells::new(2, 1, 6, 3), true)];
        assert_eq!(d.plan(&moved, 30).gone, [at], "{protocol:?}: moved");
        assert_eq!(d.plan(&[], 30).gone, [at], "{protocol:?}: gone");
    }
}
