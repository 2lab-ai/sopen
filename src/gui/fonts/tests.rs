//! The windows' font in the 8×16 cells: where the cell painter's glyphs land — Latin, the
//! frames, and Hangul in the installed faces a window may get — at 1 and 2 pixels per point,
//! read from the meshes and the font atlas egui hands the renderer; one cell per row of every
//! text egui lays out itself; `⌘` in one face.

use super::*;
use crate::gui::cells::{self, Buffer, Cells, Pen};
use crate::gui::chrome::{self, CELL, PALETTE};
use eframe::egui::{
    self, Color32, FallbackRequest, FontInsert, FontPriority, InsertFontFamily, Pos2, Rect, Vec2,
};
use std::sync::Arc;

/// What eframe does for every window (`add_font_provider(SystemFontProvider::new())` in
/// its native integration): egui then has a glyph for Hangul — on a machine with a Hangul
/// font, which is also what [`hangul`] finds.
#[test]
fn a_window_draws_hangul_with_the_font_hangul_finds() {
    let Some(face) = hangul() else {
        eprintln!("skipping: no installed font with Hangul");
        return;
    };
    assert!(face.name.starts_with("system:"), "{}", face.name);
    let font = ab_glyph::FontRef::try_from_slice_and_index(face.bytes(), face.index())
        .expect("the face parses");
    use ab_glyph::Font as _;
    assert_ne!(font.glyph_id('한').0, 0, "{} has 한", face.name);

    let font_id = egui::FontId::proportional(14.0);
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        ui.fonts_mut(|f| assert!(!f.has_glyph(&font_id, '한'), "built-in fonts lack it"));
    });
    out.textures_delta.clear();
    ctx.add_font_provider(std::sync::Arc::new(SystemFontProvider::new()));
    let mut out = ctx.run_ui(Default::default(), |ui| {
        ui.fonts_mut(|f| assert!(f.has_glyph(&font_id, '한'), "found on demand"));
    });
    out.textures_delta.clear();
}

#[test]
fn the_fallback_is_egui_s_built_in_font_without_hangul() {
    let face = fallback();
    let font = ab_glyph::FontRef::try_from_slice_and_index(face.bytes(), face.index())
        .expect("the face parses");
    use ab_glyph::Font as _;
    assert_ne!(font.glyph_id('a').0, 0);
    assert_eq!(font.glyph_id('한').0, 0);
}

// ---------------------------------------------------------------------------------------------
// A window's fonts.

/// A provider standing for eframe's system font provider on a machine whose Hangul face is
/// `face`: it answers with `face` for whatever it has.
fn provider_of(face: &Face) -> Arc<dyn eframe::egui::epaint::text::FontProvider> {
    let (name, data) = (face.name.clone(), face.data.clone());
    Arc::new(move |request: &FallbackRequest<'_>| {
        Some(FontInsert {
            name: name.clone(),
            data: data.clone(),
            families: vec![InsertFontFamily {
                family: request.family.clone(),
                priority: FontPriority::Lowest,
            }],
        })
    })
}

/// A window's context as the shell sets it up before its first frame (`gui::attempt`), on a
/// machine whose system font provider finds `face` for Hangul: the skin, the provider, the
/// window's own fonts.
fn window_with(face: &Face) -> egui::Context {
    let ctx = egui::Context::default();
    ctx.add_font_provider(provider_of(face));
    install_window(&ctx, Some(face));
    ctx
}

/// A window's context on this machine, as the shell sets it up: the skin, eframe's own system
/// font provider, the Hangul face that provider gives pinned.
fn window_here() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.add_font_provider(Arc::new(SystemFontProvider::new()));
    install_window(&ctx, window_hangul());
    ctx
}

/// The font atlas as the passes' texture deltas built it.
#[derive(Default)]
struct Atlas {
    width: usize,
    pixels: Vec<Color32>,
}

impl Atlas {
    fn apply(&mut self, delta: &egui::TexturesDelta) {
        for (id, deltas) in &delta.set {
            if *id != egui::TextureId::default() {
                continue;
            }
            for d in deltas.iter() {
                let egui::ImageData::Color(image) = &d.image;
                match d.pos {
                    None => {
                        self.width = image.size[0];
                        self.pixels = image.pixels.clone();
                    }
                    Some([x0, y0]) => {
                        for y in 0..image.size[1] {
                            let at = (y0 + y) * self.width + x0;
                            let row = &image.pixels[y * image.size[0]..(y + 1) * image.size[0]];
                            self.pixels[at..at + row.len()].copy_from_slice(row);
                        }
                    }
                }
            }
        }
    }

    fn alpha(&self, x: usize, y: usize) -> u8 {
        self.pixels[y * self.width + x].a()
    }
}

/// One glyph the cell painter drew: its text, its cells, the bounds of its mesh's vertices, and
/// its ink — where its pixels in the atlas have any coverage — in points; `None` for a glyph
/// with no pixels.
#[derive(Debug)]
struct Drawn {
    text: String,
    /// The galley the painter laid out for it, and its glyph's left edge and advance in it.
    size: Vec2,
    left: f32,
    advance: f32,
    cells: Rect,
    verts: Rect,
    ink: Option<Rect>,
}

/// `buf` painted with its cell (0, 0) at the window's corner, in a new context from `window` at
/// `ppp` pixels per point: every glyph drawn, as the renderer gets it (the context's whole atlas
/// is in its first pass's delta). Two passes, as a window's first frames: the second lays out
/// with what the first discovered.
fn drawn(window: impl Fn() -> egui::Context, ppp: f32, buf: &Buffer) -> Vec<Drawn> {
    let ctx = window();
    let mut atlas = Atlas::default();
    let mut shapes = vec![];
    for _ in 0..2 {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 400.0))),
            max_texture_side: Some(8192),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let mut out = ctx.run_ui(raw, |ui| cells::paint(ui.painter(), Pos2::ZERO, buf, None));
        atlas.apply(&out.textures_delta);
        out.textures_delta.clear();
        shapes = std::mem::take(&mut out.shapes);
    }
    let mut seen = vec![];
    for clipped in shapes {
        let egui::Shape::Text(t) = clipped.shape else {
            continue;
        };
        let text = t.galley.text().to_string();
        let n = cells::width(&text).max(1) as f32;
        let own = Rect::from_min_size(t.pos, Vec2::new(n * CELL.x, CELL.y));
        let (mut verts, mut ink) = (Rect::NOTHING, Rect::NOTHING);
        for row in &t.galley.rows {
            let at = t.pos.to_vec2() + row.pos.to_vec2();
            for quad in row.visuals.mesh.vertices.chunks(4) {
                let mut r = Rect::NOTHING;
                let mut uv = Rect::NOTHING;
                for v in quad {
                    r.extend_with(v.pos + at);
                    uv.extend_with(v.uv);
                }
                verts = verts.union(r);
                // A glyph's quad is its bitmap, one texel a pixel: the rows and the columns
                // with coverage.
                let (x0, x1) = (uv.min.x as usize, uv.max.x as usize);
                let (y0, y1) = (uv.min.y as usize, uv.max.y as usize);
                let rows: Vec<usize> = (y0..y1)
                    .filter(|&y| (x0..x1).any(|x| atlas.alpha(x, y) > 0))
                    .collect();
                let cols: Vec<usize> = (x0..x1)
                    .filter(|&x| (y0..y1).any(|y| atlas.alpha(x, y) > 0))
                    .collect();
                let span = |inked: &[usize], from: usize, at: f32| {
                    let (first, last) = (*inked.first()? - from, *inked.last()? - from);
                    Some((at * ppp + first as f32) / ppp..=(at * ppp + last as f32 + 1.0) / ppp)
                };
                if let (Some(x), Some(y)) = (span(&cols, x0, r.min.x), span(&rows, y0, r.min.y)) {
                    ink = ink.union(Rect::from_x_y_ranges(x, y));
                }
            }
        }
        let glyph = &t.galley.rows[0].glyphs[0];
        seen.push(Drawn {
            text,
            size: t.galley.size(),
            left: glyph.pos.x,
            advance: glyph.advance_width,
            cells: own,
            verts,
            ink: ink.is_positive().then_some(ink),
        });
    }
    seen
}

/// `rows` of text, one a row, in the window's body colours.
fn buffer(rows: &[&str]) -> Buffer {
    let width = rows.iter().map(|r| cells::width(r)).max().unwrap_or(0) as u16;
    let mut buf = Buffer::empty(Cells::new(0, 0, width, rows.len() as u16));
    let pen = Pen::new(PALETTE.text, PALETTE.back);
    for (y, row) in rows.iter().enumerate() {
        cells::put(&mut buf, 0, y as u16, row, usize::from(width), pen);
    }
    buf
}

// ---------------------------------------------------------------------------------------------
// Hangul.

/// The syllables the ink is held to: 한 and 글 (the sample), 구 (its stem the owner saw cut,
/// 2026-11-30), 뷁 and 릏 (the deepest and the tallest in the faces measured), and ㅇ's round,
/// whose closing line was under the next row.
const HANGUL: &str = "한글구뷁릏ㅇ";

/// An installed face by its family name, from a font file that may hold several: `None` where
/// the file is not there.
fn installed(path: &str, family: &str) -> Option<Face> {
    let bytes = std::fs::read(path).ok()?;
    let count = if bytes.starts_with(b"ttcf") {
        u32::from_be_bytes(bytes[8..12].try_into().unwrap())
    } else {
        1
    };
    let index = (0..count).find(|&i| family_name(&bytes, i).as_deref() == Some(family))?;
    let data = eframe::egui::FontData::from_blob(Arc::new(bytes), index);
    Some(Face {
        name: format!("test:{family}"),
        data,
    })
}

/// The family name (name ID 1) of face `index` in a font file: its Windows (US English) or its
/// Mac (Roman) record — Apple's fonts have only the latter.
fn family_name(bytes: &[u8], index: u32) -> Option<String> {
    let be16 = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let start = if bytes.starts_with(b"ttcf") {
        be32(12 + 4 * index as usize)? as usize
    } else {
        0
    };
    let tables = usize::from(be16(start + 4)?);
    let name = (0..tables)
        .map(|i| start + 12 + 16 * i)
        .find(|&r| bytes.get(r..r + 4) == Some(b"name"))
        .and_then(|r| be32(r + 8))? as usize;
    let (count, strings) = (usize::from(be16(name + 2)?), usize::from(be16(name + 4)?));
    (0..count).find_map(|i| {
        let r = name + 6 + 12 * i;
        let record = (be16(r)?, be16(r + 2)?, be16(r + 4)?, be16(r + 6)?);
        let (len, off) = (usize::from(be16(r + 8)?), usize::from(be16(r + 10)?));
        let raw = bytes.get(name + strings + off..name + strings + off + len)?;
        match record {
            (3, 1, 0x409, 1) => {
                let units: Vec<u16> = raw
                    .chunks(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16(&units).ok()
            }
            (1, 0, 0, 1) if raw.is_ascii() => String::from_utf8(raw.to_vec()).ok(),
            _ => None,
        }
    })
}

/// Where the Hangul glyphs of [`HANGUL`] painted in a context from `window` fall outside their
/// own row, or within a point of its foot, or off the middle of their two cells — at 1 pixel per
/// point (the laptop's screen) and at 2 (a Mac's); each face's ink is printed, held or not.
fn hangul_outside_its_row(window: impl Fn() -> egui::Context, face: &str) -> Vec<String> {
    let mut out = vec![];
    for ppp in [1.0, 2.0] {
        let glyphs = drawn(&window, ppp, &buffer(&[HANGUL, HANGUL]));
        assert_eq!(glyphs.len(), 12, "{face}: every glyph drawn");
        let inks: Vec<String> = (glyphs[..6].iter())
            .map(|g| {
                let ink = g.ink.map(|i| i.y_range());
                format!("{} {:?}", g.text, ink.map(|r| (r.min, r.max)))
            })
            .collect();
        eprintln!(
            "{face} at {ppp}x, ink in its row 0..16: {}",
            inks.join(", ")
        );
        for g in &glyphs {
            if g.verts.min.y < g.cells.min.y || g.verts.max.y > g.cells.max.y - 1.0 {
                out.push(format!(
                    "{face} at {ppp}x: {:?} reaches {:?} in its row {:?}",
                    g.text,
                    g.verts.y_range(),
                    g.cells.y_range(),
                ));
            }
            // Centred in its two cells, to the nearest point.
            let centre = (g.cells.width() - g.advance) / 2.0;
            if (g.left - centre).abs() > 0.5 {
                out.push(format!(
                    "{face} at {ppp}x: {:?} at {} of its {} points, {} wide",
                    g.text,
                    g.left,
                    g.cells.width(),
                    g.advance
                ));
            }
        }
    }
    out
}

/// The Hangul face this machine's system font provider gives a window.
#[test]
fn hangul_stays_in_its_row_in_the_face_this_machine_gives() {
    if hangul().is_none() {
        eprintln!("skipping: no installed font with Hangul");
        return;
    }
    let ctx = window_here();
    let found = drawn(|| ctx.clone(), 1.0, &buffer(&[HANGUL]));
    assert_eq!(found.len(), 6);
    let names: Vec<String> = ctx.fonts(|f| {
        (f.discovered_fonts().iter())
            .map(|insert| insert.name.clone())
            .collect()
    });
    let pinned = window_hangul().map(|f| (f.name.clone(), hangul_tweak(f)));
    eprintln!("the provider's Hangul face here: pinned {pinned:?}, discovered {names:?}");
    let outside = hangul_outside_its_row(window_here, "this machine's face");
    assert!(outside.is_empty(), "{outside:#?}");
}

/// The faces the owner's laptop has (KDE, ko_KR: fontconfig gives Noto Sans Mono CJK KR for
/// monospace and WenQuanYi Zen Hei for sans-serif) and the Mac's, each wherever its file is
/// installed; a face whose file is not here is skipped, with a line saying so — except Noto
/// Sans CJK under `SOPEN_REQUIRE_CJK=1` (CI's Ubuntu installs `fonts-noto-cjk`), the face the
/// owner saw cut.
#[test]
fn hangul_stays_in_its_row_in_each_face_measured() {
    let noto = [
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ];
    let faces: [(&[&str], &str); 4] = [
        (&noto, "Noto Sans Mono CJK KR"),
        (&noto, "Noto Sans CJK KR"),
        (
            &["/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc"],
            "WenQuanYi Zen Hei",
        ),
        (
            &["/System/Library/Fonts/AppleSDGothicNeo.ttc"],
            "Apple SD Gothic Neo",
        ),
    ];
    let require_cjk = std::env::var_os("SOPEN_REQUIRE_CJK").is_some_and(|v| v == "1");
    let mut outside = vec![];
    for (paths, family) in faces {
        let Some(face) = paths.iter().find_map(|p| installed(p, family)) else {
            assert!(
                !(require_cjk && paths == noto),
                "SOPEN_REQUIRE_CJK=1 and {family} is in none of {paths:?}"
            );
            eprintln!("skipping {family}: not in {paths:?}");
            continue;
        };
        outside.extend(hangul_outside_its_row(|| window_with(&face), family));
    }
    assert!(outside.is_empty(), "{outside:#?}");
}

// ---------------------------------------------------------------------------------------------
// Latin, frames, rows.

/// A cell galley is one cell tall: a glyph laid out alone, Latin or Hangul, takes no clip of its
/// own for its height.
#[test]
fn a_glyph_alone_is_one_cell_tall() {
    let skin = || {
        let ctx = egui::Context::default();
        chrome::install(&ctx);
        ctx
    };
    for window in [window_here as fn() -> egui::Context, skin] {
        for ppp in [1.0, 2.0] {
            for g in &drawn(window, ppp, &buffer(&["Hg|한"])) {
                assert_eq!(g.size.y, CELL.y, "{:?} at {ppp}x", g.text);
            }
        }
    }
}

/// Latin glyphs are a cell wide and their ink stays in their row: at 2 pixels per point all of
/// it; at 1, where the baseline is a whole pixel, `g`'s tail keeps the row's last line and the
/// ring of `Å` (13.25 points over the baseline) reaches at most one pixel line over its top.
#[test]
fn latin_stays_in_its_row() {
    let text = "Hgy|ÉÅ_";
    for ppp in [1.0, 2.0] {
        let glyphs = drawn(window_here, ppp, &buffer(&[text, text]));
        assert_eq!(glyphs.len(), 14);
        for g in &glyphs {
            assert_eq!(g.size.x, CELL.x, "{:?} at {ppp}x", g.text);
            let over = if ppp == 1.0 && g.text == "Å" {
                1.0
            } else {
                0.0
            };
            assert!(
                g.verts.min.y >= g.cells.min.y - over && g.verts.max.y <= g.cells.max.y,
                "{:?} at {ppp}x reaches {:?} in its row {:?}",
                g.text,
                g.verts.y_range(),
                g.cells.y_range(),
            );
        }
        let line = laid_out(window_here, ppp, &text.repeat(10));
        assert_eq!(line.x, 70.0 * CELL.x, "a line of 70 is 70 cells at {ppp}x");
    }
}

/// `text` as egui lays it out in one galley in the skin's font, in a pass of a new context from
/// `window` at `ppp` pixels per point.
fn laid_out(window: impl Fn() -> egui::Context, ppp: f32, text: &str) -> Vec2 {
    let ctx = window();
    let mut raw = egui::RawInput::default();
    raw.viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .native_pixels_per_point = Some(ppp);
    let mut size = Vec2::ZERO;
    let mut out = ctx.run_ui(raw, |ui| {
        size = ui.fonts_mut(|f| {
            f.layout_no_wrap(text.to_string(), chrome::font(), Color32::WHITE)
                .size()
        });
    });
    out.textures_delta.clear();
    size
}

/// A frame's glyphs join: a 3×3 box in single and in double lines, a rule, and a scroll bar
/// (↑, the ░ track with the thumb, ↓) — each frame glyph's ink inside its own cell, reaching the
/// edges where it meets its neighbour, so no gap shows between cells and nothing overshoots
/// into the row above or below.
#[test]
fn frames_join_inside_their_cells() {
    let mut buf = Buffer::empty(Cells::new(0, 0, 12, 6));
    cells::frame(&mut buf, Cells::new(0, 0, 3, 3), "", false);
    cells::frame(&mut buf, Cells::new(4, 0, 3, 3), "", true);
    cells::frame(&mut buf, Cells::new(0, 3, 7, 3), "", false);
    cells::rule(&mut buf, Cells::new(0, 3, 7, 3), 4, false);
    cells::scroll_bar(&mut buf, 8, 0, 6, Some(0.5));
    for ppp in [1.0, 2.0] {
        let glyphs = drawn(window_here, ppp, &buf);
        let mut framed = 0;
        for g in glyphs
            .iter()
            .filter(|g| g.text.chars().any(cells::frame_glyph))
        {
            framed += 1;
            let ink = g.ink.expect("a frame glyph has ink");
            assert!(
                g.cells.contains_rect(g.verts),
                "{:?} at {ppp}x: {:?} outside its cell {:?}",
                g.text,
                g.verts,
                g.cells
            );
            let c = g.text.chars().next().unwrap();
            if "│║├┤╟╢└┘╚╝░".contains(c) {
                assert_eq!(
                    ink.min.y, g.cells.min.y,
                    "{c:?} at {ppp}x meets the row above"
                );
            }
            if "│║├┤╟╢┌┐╔╗░".contains(c) {
                assert_eq!(
                    ink.max.y, g.cells.max.y,
                    "{c:?} at {ppp}x meets the row below"
                );
            }
            if "─═┌└╔╚├╟".contains(c) {
                assert_eq!(ink.max.x, g.cells.max.x, "{c:?} at {ppp}x meets its right");
            }
            if "─═┐┘╗╝┤╢".contains(c) {
                assert_eq!(ink.min.x, g.cells.min.x, "{c:?} at {ppp}x meets its left");
            }
        }
        assert!(framed > 30, "{framed} frame glyphs");
    }
}

/// Every text egui lays out itself keeps a cell's row: the skin's two families, a label, a
/// button, a field's text and the info card's rows (`browser::prepare`).
#[test]
fn every_text_egui_lays_out_is_one_cell_tall() {
    let ctx = window_here();
    for ppp in [1.0, 2.0] {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 400.0))),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let mut field = "Hg한".to_string();
        let mut heights = vec![];
        let mut out = ctx.run_ui(raw, |ui| {
            let row = |f: &egui::FontId| ui.fonts_mut(|fonts| fonts.row_height(f));
            heights.push(("monospace", row(&chrome::font())));
            heights.push((
                "proportional",
                row(&egui::FontId::proportional(chrome::FONT_SIZE)),
            ));
            heights.push(("the info card's row", row(&chrome::mono(ui)).ceil()));
            heights.push(("a label", ui.label("Hg한").rect.height()));
            let button = ui.button("OK 한");
            heights.push((
                "a button",
                button.rect.height() - 2.0 * ui.spacing().button_padding.y,
            ));
            let edit = chrome::field(&mut field).show(ui);
            heights.push(("a field's text", edit.galley.size().y));
        });
        out.textures_delta.clear();
        for (what, h) in heights {
            assert_eq!(h, CELL.y, "{what} at {ppp}x");
        }
    }
}

/// `⌘` (every help's `Ctrl/⌘`) is one cell wide in a window, whatever the window met first —
/// Hangul (the browser on Korean names) or `⌘` itself (the hex window).
#[test]
fn the_command_symbol_is_one_cell_wide() {
    for first in ["한", "⌘"] {
        let ctx = window_here();
        let mut width = 0.0;
        for text in [first, first, "⌘", "⌘"] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                width = ui.fonts_mut(|f| {
                    f.layout_no_wrap(text.to_string(), chrome::font(), Color32::WHITE)
                        .size()
                        .x
                });
            });
            out.textures_delta.clear();
        }
        assert_eq!(width, CELL.x, "⌘ after {first:?}");
    }
}

/// Every character sopen's own chrome draws is JetBrains Mono's, or the VGA font's and drawn by
/// it — code page 437 (the hex window's column, the text viewer's control glyphs), the box and
/// block range the frames, rules, scroll bars and lanes come from, the tree's and the git panel's
/// marks, and the symbols its help and status rows write — one cell wide, its outline inside its
/// cell to within half a point (JetBrains Mono's `↔` reaches 1.07 points into each cell beside
/// it: the VGA font draws it). A frame glyph and `↔` are drawn in the frames' family, the VGA font
/// first (`cells::in_frame_font`); anything else in the skin's font, JetBrains Mono first and the
/// VGA font second.
#[test]
fn every_glyph_sopen_draws_is_in_one_of_the_two_fonts() {
    use crate::gui::chrome::{git, tree};
    use ab_glyph::Font as _;
    let jb = ab_glyph::FontRef::try_from_slice(chrome::JETBRAINS_MONO).expect("it parses");
    let vga = ab_glyph::FontRef::try_from_slice(chrome::VGA).expect("it parses");
    let defs = chrome::fonts();
    let first_two = |family: egui::FontFamily| defs.families[&family][..2].to_vec();
    let (jb_name, vga_name) = (chrome::JETBRAINS_MONO_FONT, chrome::VGA_FONT);
    for family in [egui::FontFamily::Monospace, egui::FontFamily::Proportional] {
        assert_eq!(first_two(family), [jb_name, vga_name]);
    }
    let frames = egui::FontFamily::Name(chrome::FRAME_FAMILY.into());
    assert_eq!(first_two(frames), [vga_name, jb_name]);

    let mut drawn: Vec<char> = (0..=255).map(chrome::cp437).collect();
    drawn.extend('\u{2500}'..='\u{259F}');
    drawn.extend([tree::OPEN, tree::CLOSED, tree::LINK, tree::HIDDEN]);
    drawn.extend(tree::SCAN_MARKS);
    drawn.extend([
        git::COMMIT,
        git::CHECKED_OUT,
        git::STASH,
        git::UNCOMMITTED,
        git::CUT,
        git::DOTTED,
        git::CURRENT,
        git::BOTH,
        git::VIEWED,
        git::FOLDER,
        git::AHEAD,
        git::BEHIND,
    ]);
    drawn.extend("…·←↑→↓↔—–×•⌘⇧⌥▲▼►◄§°".chars());
    let has = |font: &ab_glyph::FontRef<'_>, c: char| font.glyph_id(c).0 != 0 || c == ' ';
    let skin = || {
        let ctx = egui::Context::default();
        chrome::install(&ctx);
        ctx
    };
    // The x of a glyph's outline in points, at the size egui draws its face at.
    let span = |font: &ab_glyph::FontRef<'_>, size: f32, c: char| {
        let em = font.units_per_em().expect("an em");
        let o = font.outline(font.glyph_id(c))?;
        Some([o.bounds.min.x, o.bounds.max.x].map(|x| x * size / em))
    };
    let mut by_vga = String::new();
    for c in drawn {
        let (in_jb, in_vga) = (has(&jb, c), has(&vga, c));
        let frame = cells::in_frame_font(c);
        assert!(in_jb || in_vga, "{c:?} is in neither font");
        let vga_draws = (frame && in_vga) || !in_jb;
        if vga_draws {
            by_vga.push(c);
        }
        let ink = if vga_draws {
            span(&vga, 16.0, c)
        } else {
            span(&jb, chrome::FONT_SIZE, c)
        };
        if let Some([left, right]) = ink {
            assert!(
                left >= -0.5 && right <= CELL.x + 0.5,
                "{c:?} spans {left}..{right} pt of its {} (drawn by {})",
                CELL.x,
                if vga_draws { "VGA" } else { "JetBrains Mono" }
            );
        }
        let font = if frame {
            chrome::frame_font()
        } else {
            chrome::font()
        };
        let size = {
            let ctx = skin();
            let mut size = Vec2::ZERO;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                size = ui.fonts_mut(|f| {
                    f.layout_no_wrap(c.to_string(), font.clone(), Color32::WHITE)
                        .size()
                });
            });
            out.textures_delta.clear();
            size
        };
        assert_eq!(size, CELL, "{c:?}");
    }
    eprintln!("drawn by the VGA font: {by_vga}");
}

/// The glyphs of `chars` laid out in a new context from `window` at `ppp` pixels per point, each
/// in the font `font_of` gives it: its quad (in points, from the galley's corner) and its
/// bitmap in the atlas, texel by texel.
fn glyph_pixels(
    window: impl Fn() -> egui::Context,
    ppp: f32,
    font_of: impl Fn(char) -> egui::FontId,
    chars: &[char],
) -> Vec<(char, Rect, Vec<u8>)> {
    let ctx = window();
    let mut atlas = Atlas::default();
    let mut galleys = vec![];
    for _ in 0..2 {
        let mut raw = egui::RawInput::default();
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let mut out = ctx.run_ui(raw, |ui| {
            galleys = (chars.iter())
                .map(|&c| {
                    ui.painter()
                        .layout_no_wrap(c.to_string(), font_of(c), Color32::WHITE)
                })
                .collect();
        });
        atlas.apply(&out.textures_delta);
        out.textures_delta.clear();
    }
    let pixels = |g: &egui::Galley| {
        let row = &g.rows[0];
        let (mut quad, mut uv) = (Rect::NOTHING, Rect::NOTHING);
        for v in &row.visuals.mesh.vertices {
            quad.extend_with(v.pos + row.pos.to_vec2());
            uv.extend_with(v.uv);
        }
        let texels = if uv.is_positive() {
            let (x0, x1, y0, y1) = (uv.min.x, uv.max.x, uv.min.y, uv.max.y);
            let (x0, x1, y0, y1) = (x0 as usize, x1 as usize, y0 as usize, y1 as usize);
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .map(|(x, y)| atlas.alpha(x, y))
                .collect()
        } else {
            vec![]
        };
        (quad, texels)
    };
    (chars.iter().zip(&galleys))
        .map(|(&c, g)| {
            let (quad, texels) = pixels(g);
            (c, quad, texels)
        })
        .collect()
}

/// Every glyph the VGA font draws — a frame's, and a code page 437 glyph JetBrains Mono lacks —
/// keeps the pixels it had as the windows' only font at 16 points: at [`chrome::FONT_SIZE`] and
/// its scale of 16 / FONT_SIZE, behind JetBrains Mono, its quad and its bitmap are the same, the
/// baseline on the same whole pixel, at 1 and 2 pixels per point.
#[test]
fn the_vga_glyphs_keep_their_pixels() {
    use ab_glyph::Font as _;
    let jb = ab_glyph::FontRef::try_from_slice(chrome::JETBRAINS_MONO).expect("it parses");
    let vga = ab_glyph::FontRef::try_from_slice(chrome::VGA).expect("it parses");
    let has = |font: &ab_glyph::FontRef<'_>, c: char| font.glyph_id(c).0 != 0;
    let by_vga: Vec<char> = (1..=255)
        .map(chrome::cp437)
        .chain('\u{2500}'..='\u{259F}')
        .filter(|&c| has(&vga, c) && (cells::frame_glyph(c) || !has(&jb, c)))
        .filter(|&c| c != '\u{A0}')
        .collect();
    assert!(by_vga.len() > 80, "{}", by_vga.len());
    // The windows' font before: the VGA font alone, at 16 points, as `chrome::fonts` set it.
    let alone = || {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::empty();
        let font = egui::FontData::from_static(chrome::VGA).tweak(egui::FontTweak {
            hinting: Some(false),
            subpixel_binning: Some(false),
            ..Default::default()
        });
        defs.font_data.insert("vga".into(), Arc::new(font));
        defs.families
            .insert(egui::FontFamily::Monospace, vec!["vga".into()]);
        ctx.set_fonts(defs);
        ctx
    };
    let skin = || {
        let ctx = egui::Context::default();
        chrome::install(&ctx);
        ctx
    };
    let now_font = |c: char| {
        if cells::frame_glyph(c) {
            chrome::frame_font()
        } else {
            chrome::font()
        }
    };
    for ppp in [1.0, 2.0] {
        let before = glyph_pixels(alone, ppp, |_| egui::FontId::monospace(16.0), &by_vga);
        let now = glyph_pixels(skin, ppp, now_font, &by_vga);
        assert!(
            now.iter().all(|g| g.2.iter().any(|&a| a > 0)),
            "every glyph has pixels"
        );
        for (b, n) in before.iter().zip(&now) {
            assert_eq!((b.1, &b.2), (n.1, &n.2), "{:?} at {ppp}x", b.0);
        }
    }
}
