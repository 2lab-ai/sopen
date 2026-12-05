//! X7-draw2 (10 §8): half blocks' cells, sixel's bytes decoded back, iTerm2's OSC and its PNG,
//! and what a frame of iTerm2's or sixel's drawer sends and has reprinted; the answers the pick
//! reads.

use super::*;
use eframe::egui::Color32;
use inline::{colour_of, exact, iterm2, register, sixel, Inline, Protocol};

/// A 4 × 4 picture of sixteen colours, each pixel its own.
fn four_by_four() -> RgbaImage {
    RgbaImage::from_fn(4, 4, |x, y| {
        image::Rgba([
            (x * 60 + 10) as u8,
            (y * 60 + 20) as u8,
            (x * y * 15) as u8,
            255,
        ])
    })
}

fn colour(p: &image::Rgba<u8>) -> Color32 {
    Color32::from_rgb(p.0[0], p.0[1], p.0[2])
}

/// Half blocks (10 §8): a 4 × 4 picture in 4 × 2 cells of 8 × 16 pixels — a half cell 8 × 8,
/// so it fits exactly — is these cells: cell (x, y) the pixel (x, 2y) above, (x, 2y + 1) below,
/// upper first (the mutation of the colours' order fails it); in an ambiguous-wide terminal a
/// cell is the mean of the two.
#[test]
fn x7_half_blocks_of_a_4_by_4_picture_are_these_cells() {
    let picture = four_by_four();
    let cells = blocks::half_blocks(&picture, (4, 2), (8, 16));
    assert_eq!(cells.len(), 8);
    for y in 0..2u32 {
        for x in 0..4u32 {
            let got = cells[(y * 4 + x) as usize];
            let want = [
                colour(picture.get_pixel(x, 2 * y)),
                colour(picture.get_pixel(x, 2 * y + 1)),
            ];
            assert_eq!(got, want, "cell ({x}, {y}): upper, then lower");
        }
    }
    // The first cell: (10, 20, 0) over (10, 80, 0).
    assert_eq!(
        cells[0],
        [Color32::from_rgb(10, 20, 0), Color32::from_rgb(10, 80, 0)]
    );
    assert_eq!(
        blocks::mean(cells[0]),
        Color32::from_rgb(10, 50, 0),
        "one pixel a cell where ▀ is two cells wide"
    );
}

/// The picture keeps its aspect by the cell's pixel ratio, centred on black: a 2 × 1 picture in
/// 10 × 10 cells of 10 × 20 pixels (a half cell square) is 10 half cells across and 5 down,
/// rows 7–11 of 20; a square one in 10 × 5 cells of 9 × 20 pixels (a half cell 9 × 10: the
/// region 90 × 100 pixels) is 10 across, 9 down.
#[test]
fn x7_half_blocks_keep_the_aspect_by_the_cells_pixel_ratio() {
    let back = chrome::PALETTE.picture_back;
    let lit = |picture: &RgbaImage, cells: (u16, u16), cell: (u16, u16)| {
        let got = blocks::half_blocks(picture, cells, cell);
        let w = usize::from(cells.0);
        let mut on = vec![];
        for (k, two) in got.iter().enumerate() {
            for (half, c) in two.iter().enumerate() {
                if *c != back {
                    on.push(((k % w) as u32, (2 * (k / w) + half) as u32));
                }
            }
        }
        let xs = on.iter().map(|p| p.0);
        let ys = on.iter().map(|p| p.1);
        (
            xs.clone().min().unwrap(),
            xs.max().unwrap(),
            ys.clone().min().unwrap(),
            ys.max().unwrap(),
        )
    };
    let wide = RgbaImage::from_pixel(2, 1, image::Rgba([200, 40, 40, 255]));
    assert_eq!(lit(&wide, (10, 10), (10, 20)), (0, 9, 7, 11));
    let square = RgbaImage::from_pixel(100, 100, image::Rgba([40, 200, 40, 255]));
    assert_eq!(lit(&square, (10, 5), (9, 20)), (0, 9, 0, 8));
}

/// The palette's register is the 256-colour table's nearest colour as `cells::index256` finds
/// it, less 16 — at every 5th level of each channel and at the levels' ties.
#[test]
fn x7_sixels_palette_is_the_256_colour_tables() {
    let mut levels: Vec<u8> = (0..=255).step_by(5).collect();
    levels.extend([
        47, 48, 114, 115, 116, 154, 155, 156, 194, 195, 196, 234, 235, 236, 7, 13,
    ]);
    for &r in &levels {
        for &g in &levels {
            for &b in &levels {
                let want = crate::gui::cells::index256(Color32::from_rgb(r, g, b)) - 16;
                assert_eq!(register(r, g, b), want, "({r}, {g}, {b})");
            }
        }
    }
    assert_eq!(colour_of(0), [0, 0, 0]);
    assert_eq!(colour_of(215), [255, 255, 255]);
    assert_eq!(colour_of(216), [8, 8, 8]);
    assert_eq!(colour_of(239), [238, 238, 238]);
}

/// A sixel decoded (a test's own decoder, of what [`sixel`] writes): its raster size, and each
/// pixel's colour from the registers it defines (percent back to 0–255); `None` where no
/// register painted it.
pub(crate) fn unsixel(bytes: &str) -> (u32, u32, Vec<Option<[u8; 3]>>) {
    let body = bytes
        .strip_prefix("\x1bP0;1;0q\"")
        .and_then(|b| b.strip_suffix("\x1b\\"))
        .expect("DCS 0;1;0 q, raster attributes, ST");
    let raster_end = body.find('#').unwrap_or(body.len());
    let n: Vec<u32> = body[..raster_end]
        .split(';')
        .map(|n| n.parse().unwrap())
        .collect();
    let (w, h) = (n[2], n[3]);
    let mut px = vec![None; (w * h) as usize];
    let mut palette = std::collections::HashMap::new();
    let mut colour = 0u32;
    let (mut x, mut band) = (0u32, 0u32);
    let b = body.as_bytes();
    let mut i = raster_end;
    let number = |i: &mut usize| -> u32 {
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        body[start..*i].parse().unwrap()
    };
    while i < b.len() {
        match b[i] {
            b'#' => {
                i += 1;
                let r = number(&mut i);
                if b.get(i) == Some(&b';') {
                    i += 1;
                    let mut v = vec![];
                    for _ in 0..4 {
                        v.push(number(&mut i));
                        if v.len() < 4 && b.get(i) == Some(&b';') {
                            i += 1;
                        }
                    }
                    assert_eq!(v[0], 2, "RGB");
                    let back = |p: u32| ((p * 255 + 50) / 100) as u8;
                    palette.insert(r, [back(v[1]), back(v[2]), back(v[3])]);
                } else {
                    colour = r;
                }
            }
            b'$' => {
                x = 0;
                i += 1;
            }
            b'-' => {
                x = 0;
                band += 1;
                i += 1;
            }
            b'!' => {
                i += 1;
                let count = number(&mut i);
                let c = b[i] - 63;
                i += 1;
                for _ in 0..count {
                    paint(&mut px, (w, h), (x, band), c, palette[&colour]);
                    x += 1;
                }
            }
            c @ 63..=126 => {
                paint(&mut px, (w, h), (x, band), c - 63, palette[&colour]);
                x += 1;
                i += 1;
            }
            other => panic!("a byte sixel does not have: {other:#x}"),
        }
    }
    (w, h, px)
}

/// One sixel (`bits`, its six pixels from the top) of colour `c` at column `x` of `band`.
fn paint(
    px: &mut [Option<[u8; 3]>],
    (w, h): (u32, u32),
    (x, band): (u32, u32),
    bits: u8,
    c: [u8; 3],
) {
    for dy in 0..6 {
        let y = band * 6 + dy;
        if bits & (1 << dy) != 0 {
            assert!(x < w && y < h, "a sixel outside its raster: ({x}, {y})");
            let at = &mut px[(y * w + x) as usize];
            assert!(at.is_none(), "({x}, {y}) painted twice");
            *at = Some(c);
        }
    }
}

/// Whether two colours are within 2 of each other in every channel (RGB in whole percent).
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter()
        .zip(b)
        .all(|(&x, y)| (i32::from(x) - i32::from(y)).abs() <= 2)
}

/// Sixel (10 §8): a picture's bytes decode back to the picture through the palette — every
/// pixel painted once, by the register of its nearest table colour, within 2 of that colour per
/// channel (RGB in whole percent); a picture of the table's own colours comes back within those
/// 2 — over two bands and part of a third (13 rows), runs of four and more as `!n`.
#[test]
fn x7_a_sixel_decodes_back_to_the_picture_within_the_palettes_error() {
    let mut seed = 0x9e37_79b9_u32;
    let picture = RgbaImage::from_fn(23, 13, |x, y| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        // Runs: the left half in rows of one colour, the right half noise.
        match x < 12 {
            true => image::Rgba([(y * 19) as u8, 95, 175, 255]),
            false => {
                let [r, g, b, _] = seed.to_le_bytes();
                image::Rgba([r, g, b, 255])
            }
        }
    });
    let bytes = sixel(&picture);
    assert!(bytes.contains('!'), "runs encoded: {bytes:?}");
    let (w, h, px) = unsixel(&bytes);
    assert_eq!((w, h), (23, 13));
    for (k, p) in picture.pixels().enumerate() {
        let got = px[k].unwrap_or_else(|| panic!("pixel {k} not painted"));
        let want = colour_of(register(p.0[0], p.0[1], p.0[2]));
        assert!(
            near(got, want),
            "pixel {k}: {got:?} for the palette's {want:?} (of {:?})",
            p.0
        );
    }
    // The palette's own colours come back as they are, within the percent's rounding.
    let own = RgbaImage::from_fn(6, 6, |x, y| {
        let [r, g, b] = colour_of((x * 36 + y * 5) as u8);
        image::Rgba([r, g, b, 255])
    });
    let (_, _, px) = unsixel(&sixel(&own));
    for (k, p) in own.pixels().enumerate() {
        let got = px[k].unwrap();
        assert!(
            near(got, [p.0[0], p.0[1], p.0[2]]),
            "{k}: {got:?} {:?}",
            p.0
        );
    }
}

/// A 2 × 2 sixel's exact bytes (golden): registers defined in percent, one band, `$` between
/// registers, the trailing empty sixels left out — red over green, blue over white.
#[test]
fn x7_a_2_by_2_sixel_is_these_bytes() {
    let px = [[255, 0, 0], [0, 0, 255], [0, 255, 0], [255, 255, 255]];
    let picture = RgbaImage::from_fn(2, 2, |x, y| {
        let [r, g, b] = px[(y * 2 + x) as usize];
        image::Rgba([r, g, b, 255])
    });
    assert_eq!(
        sixel(&picture),
        "\x1bP0;1;0q\"1;1;2;2#5;2;0;0;100#30;2;0;100;0#180;2;100;0;0#215;2;100;100;100\
         #5?@$#30A$#180@$#215?A\x1b\\"
    );
}

/// iTerm2 (10 §8): the OSC for a 2 × 2 picture over 3 × 1 cells is these bytes (golden: the PNG
/// is `image`'s encoder's at the locked version; ImageMagick reads the 82 bytes back as the four
/// pixels, 2026-12-01), and its PNG decodes back to the picture's RGB.
#[test]
fn x7_iterm2s_osc_for_a_2_by_2_picture() {
    let px = [[255, 0, 0], [0, 0, 255], [0, 255, 0], [255, 255, 255]];
    let picture = RgbaImage::from_fn(2, 2, |x, y| {
        let [r, g, b] = px[(y * 2 + x) as usize];
        image::Rgba([r, g, b, 255])
    });
    let osc = iterm2(&picture, Cells::new(4, 2, 3, 1));
    let (keys, payload) = osc
        .strip_prefix("\x1b]1337;File=")
        .and_then(|o| o.strip_suffix('\x07'))
        .and_then(|o| o.split_once(':'))
        .expect("OSC 1337 ; File = keys : payload BEL");
    let png = super::unbase64(payload);
    assert_eq!(
        keys,
        format!(
            "inline=1;size={};width=3;height=1;preserveAspectRatio=0;doNotMoveCursor=1",
            png.len()
        )
    );
    let back = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .unwrap()
        .to_rgb8();
    assert_eq!(back.dimensions(), (2, 2));
    for (k, p) in back.pixels().enumerate() {
        assert_eq!(p.0, px[k], "pixel {k}");
    }
    assert_eq!(osc, GOLDEN_ITERM2);
}

/// [`x7_iterm2s_osc_for_a_2_by_2_picture`]'s bytes.
const GOLDEN_ITERM2: &str = "\x1b]1337;File=inline=1;size=82;width=3;height=1;\
    preserveAspectRatio=0;doNotMoveCursor=1:iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAGUlEQVR4\
    AQEOAPH/AP8AAAAA/wAA/wD///8f7gX7ui4bRQAAAABJRU5ErkJggg==\x07";

fn shown(key: u64, at: Cells, whole: bool) -> Shown {
    Shown {
        picture: Picture {
            key,
            pixels: std::sync::Arc::new(four_by_four()),
        },
        at,
        whole,
        kind: Kind::Picture,
    }
}

/// What one frame of an inline drawer on a 30-row screen does: its plan, then what it sends
/// after `printed`.
fn frame(
    d: &mut Inline,
    shown: &[Shown],
    printed: &[(u16, u16)],
    reprint: bool,
) -> (Vec<usize>, Vec<Cells>, String) {
    if reprint {
        d.forget();
    }
    let plan = d.plan(shown, 30);
    let sent = d.send(shown, &plan, printed, reprint);
    (plan.draw, plan.gone, sent)
}

/// The drawer of iTerm2 and sixel (10 §8): a region → sent at its top-left cell; the same again
/// → nothing; covered → not drawn, its cells reprinted (`gone`); uncovered → sent again; a cell
/// printed inside it (an ambiguous-wide row printed whole) → sent again, beside it → nothing; a
/// whole reprint → sent again; moved → its old cells reprinted, sent at the new; on the screen's
/// last row → not drawn (the cursor would go below it); gone → reprinted; leaving → the screen
/// erased, once.
#[test]
fn x7_an_inline_picture_is_sent_once_and_its_cells_reprinted_when_it_goes() {
    for protocol in [Protocol::Iterm2, Protocol::Sixel] {
        let mut d = Inline::new(protocol, (8, 16));
        let at = Cells::new(4, 3, 6, 4);
        let (draw, gone, sent) = frame(&mut d, &[shown(1, at, true)], &[], false);
        assert_eq!((draw, gone), (vec![0], vec![]), "{protocol:?}");
        assert!(sent.starts_with("\x1b[4;5H"), "at its top-left: {sent:?}");
        let again = frame(&mut d, &[shown(1, at, true)], &[(0, 0)], false);
        assert_eq!(again, (vec![0], vec![], String::new()), "no change");
        let covered = frame(&mut d, &[shown(1, at, false)], &[], false);
        assert_eq!(covered, (vec![], vec![at], String::new()), "covered");
        let (_, gone, sent) = frame(&mut d, &[shown(1, at, true)], &[], false);
        assert!(gone.is_empty() && !sent.is_empty(), "uncovered: sent again");
        let (_, _, sent) = frame(&mut d, &[shown(1, at, true)], &[(9, 6)], false);
        assert!(!sent.is_empty(), "a cell printed inside it: sent again");
        let (_, _, sent) = frame(&mut d, &[shown(1, at, true)], &[(10, 6)], false);
        assert!(sent.is_empty(), "a cell printed beside it: nothing");
        let (_, _, sent) = frame(&mut d, &[shown(1, at, true)], &[], true);
        assert!(!sent.is_empty(), "after a whole reprint: sent again");
        let moved = Cells::new(4, 5, 6, 4);
        let (_, gone, sent) = frame(&mut d, &[shown(1, moved, true)], &[], false);
        assert_eq!(gone, [at], "its old cells reprinted");
        assert!(sent.starts_with("\x1b[6;5H"), "at the new: {sent:?}");
        let low = Cells::new(4, 26, 6, 4);
        let (draw, gone, sent) = frame(&mut d, &[shown(1, low, true)], &[], false);
        assert_eq!((draw, gone, sent), (vec![], vec![moved], String::new()));
        assert_eq!(d.leave(), "", "nothing drawn: nothing to erase");
        frame(&mut d, &[shown(1, at, true)], &[], false);
        let (_, gone, _) = frame(&mut d, &[], &[], false);
        assert_eq!(gone, [at], "gone: reprinted");
        frame(&mut d, &[shown(2, at, true)], &[], false);
        assert_eq!(d.leave(), "\x1b[0m\x1b[2J", "leaving erases the screen");
        assert_eq!(d.leave(), "", "once");
    }
}

/// What sixel draws for cells: exactly their pixels across, their height cut to whole bands of
/// six — 6 × 4 cells of 8 × 16 → 48 × 60 (64 less 4), never into the row below; a cell's size
/// that divides — 10 × 18 → 60 × 72, all of it. iTerm2 sends the picture fitted to the cells'
/// pixels, scaled by the terminal over its cells.
#[test]
fn x7_a_sixel_is_its_cells_pixels_in_whole_bands() {
    let raster = |cell: (u16, u16)| {
        let mut d = Inline::new(Protocol::Sixel, cell);
        let at = Cells::new(0, 0, 6, 4);
        let (_, _, sent) = frame(&mut d, &[shown(1, at, true)], &[], false);
        let (w, h, px) = unsixel(sent.split_once('H').unwrap().1);
        assert!(px.iter().all(Option::is_some), "every pixel painted");
        (w, h)
    };
    assert_eq!(raster((8, 16)), (48, 60));
    assert_eq!(raster((10, 18)), (60, 72));
    assert_eq!(exact(&four_by_four(), 48, 60).dimensions(), (48, 60));
    let mut d = Inline::new(Protocol::Iterm2, (8, 16));
    let at = Cells::new(0, 0, 6, 4);
    let (_, _, sent) = frame(&mut d, &[shown(1, at, true)], &[], false);
    assert!(sent.contains(";width=6;height=4;"), "{sent:?}");
}

/// The answers the pick reads (10 §8): `ReportCellSize` ended by BEL as well as ST, its scale
/// applied (none: 1); an unended string is still coming; sixel's cell is the smallest each way
/// of all that were said.
#[test]
fn x7_the_answers_iterm2s_cell_size_and_sixels_cell() {
    let bel = answers_of(b"\x1b]1337;ReportCellSize=17.0;8.0\x07\x1b[?62;4c");
    assert_eq!((bel.cell_report, bel.reported), (true, Some((8, 17))));
    assert!(bel.sixel);
    let coming = answers_of(b"\x1bP>|iTerm2 3.5");
    assert_eq!(coming.version, None, "unended");
    assert_eq!(
        answers_of(b"\x1bP>|iTerm2 3.5.0\x1b\\").version,
        Some(Version::Iterm2)
    );
    let said = Answers {
        cell: Some((8, 16)),
        reported: Some((17, 37)),
        window: Some((17, 37)),
        ..Answers::default()
    };
    assert_eq!(said.sixel_cell(), Some((8, 16)));
    let late = Answers {
        cell: Some((17, 37)),
        window: Some((16, 40)),
        ..Answers::default()
    };
    assert_eq!(late.sixel_cell(), Some((16, 37)));
    assert_eq!(Answers::default().sixel_cell(), None);
}

/// Review round 1: a reply counts only when it is valid, each field at its place — a
/// `ReportCellSize` empty, garbled, with a field missing, extra or not a positive finite number
/// is no answer (it picked iTerm2 before); `CSI 6 ; h ; w t` with an empty, a zero or an extra
/// field is no size (`6;;16;8t` was 8 × 16); DA1 with a field that is not a number says no `4`.
#[test]
fn x7_a_malformed_answer_is_no_answer() {
    for body in [
        "", "wide", "17;x;2", "17", "17;8;2;9", "-17;8", "0;8", "17;8;0", "NaN;8", "inf;8",
        "17;8;", ";17;8",
    ] {
        for end in ["\x1b\\", "\x07"] {
            let reply = format!("\x1b]1337;ReportCellSize={body}{end}");
            let a = answers_of(reply.as_bytes());
            assert_eq!(
                (a.cell_report, a.reported),
                (false, None),
                "ReportCellSize={body:?}"
            );
            assert_eq!(
                pick(a, &Env::default(), None).pictures,
                Pictures::Blocks,
                "{body:?} picks nothing"
            );
        }
    }
    for params in [
        "6;;16;8",
        "6;16",
        "6;0;8",
        "6;16;0",
        "6;16;8;1",
        "6;16;x8",
        "6;70000;8",
    ] {
        let reply = format!("\x1b[{params}t");
        assert_eq!(answers_of(reply.as_bytes()).cell, None, "CSI {params} t");
    }
    assert_eq!(answers_of(b"\x1b[6;16;8t").cell, Some((8, 16)));
    for params in ["?62;;4", "?62;4;x", "?62;4:1", "?;4"] {
        let reply = format!("\x1b[{params}c");
        assert!(!answers_of(reply.as_bytes()).sixel, "CSI {params} c");
    }
    assert!(answers_of(b"\x1b[?62;22;4c").sixel);
    // A valid reply beside a malformed one still counts.
    let both = answers_of(b"\x1b]1337;ReportCellSize=\x07\x1b]1337;ReportCellSize=16;8;2\x07");
    assert_eq!((both.cell_report, both.reported), (true, Some((16, 32))));
}

/// Review round 1: answers split across reads (the probe reads its input as it comes and reads
/// all of it again each time) — every prefix of WezTerm's whole reply says nothing the whole
/// reply does not, never a false capability or another size, and the whole says it all.
#[test]
fn x7_an_answer_split_anywhere_says_nothing_false() {
    let reply: &[u8] = b"\x1b[1;2R\x1b_Gi=31;OK\x1b\\\x1b[6;37;17t\x1bP>|WezTerm 20240203-110809\
        \x1b\\\x1b]1337;ReportCellSize=18.5;8.5;2.0\x1b\\\x1b[?65;4;6;18;22c";
    let whole = answers_of(reply);
    assert!(whole.kitty && whole.sixel && whole.cell_report);
    assert_eq!(
        (whole.version, whole.cell, whole.reported),
        (Some(Version::WezTerm), Some((17, 37)), Some((17, 37)))
    );
    for cut in 0..reply.len() {
        let part = answers_of(&reply[..cut]);
        let no_more = |p: bool, w: bool| !p || w;
        let same = |p: Option<(u16, u16)>, w: Option<(u16, u16)>| p.is_none() || p == w;
        assert!(
            no_more(part.kitty, whole.kitty)
                && no_more(part.sixel, whole.sixel)
                && no_more(part.cell_report, whole.cell_report)
                && (part.version.is_none() || part.version == whole.version)
                && same(part.cell, whole.cell)
                && same(part.reported, whole.reported),
            "cut at {cut}: {part:?}"
        );
    }
    // Cut inside each number: no smaller size read from the half of it.
    assert_eq!(answers_of(b"\x1b[6;37;1").cell, None);
    assert_eq!(
        answers_of(b"\x1b]1337;ReportCellSize=18.5;8").reported,
        None
    );
}
