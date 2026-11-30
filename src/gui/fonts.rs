//! The installed fonts sopen uses: the face a window draws Hangul in, and the faces for text
//! sopen draws into pixels itself (pasted text in the image window).
//!
//! The skin's own faces (`chrome::fonts`: JetBrains Mono, then the VGA font) have no Hangul.
//! eframe's default `system_fonts` feature puts `egui_system_font_provider` into every sopen
//! window (`NativeOptions::system_font_fallback`, on by default), and it loads an installed font
//! the first time egui meets a character the window's fonts lack. For Hangul a window does not
//! wait for that: before its first frame it pins the face that provider gives the cells' family
//! ([`install_window`]: [`window_hangul`], [`pin_hangul`]), with a tweak that keeps its ink inside
//! a cell's row — so the cells, the labels and the fields draw Hangul in one face on one baseline,
//! whatever the window met first. Not in the terminal (no font is loaded on its path, 10 §4) nor
//! in the test kit's contexts.
//!
//! [`hangul`] asks that same provider for a font with Hangul in the proportional family, to draw
//! pasted text in — where the system gives that family another face than the monospace one
//! (fontconfig's `sans-serif` against its `monospace`), not the one the window pins;
//! [`fallback`] is egui's built-in proportional font (Latin, no Hangul), for a system that has no
//! such font.

use super::chrome;
use eframe::egui::{FallbackRequest, FontData, FontDefinitions, FontFamily, FontProvider as _};
use egui_system_font_provider::SystemFontProvider;
use std::sync::OnceLock;

/// One font face: a `.ttf` / `.otf` / `.ttc` file's bytes (memory-mapped for a system font)
/// and which face in it.
pub struct Face {
    /// `system:<family>:…` for an installed font, egui's name for its built-in one.
    pub name: String,
    pub data: FontData,
}

impl Face {
    pub fn bytes(&self) -> &[u8] {
        self.data.bytes()
    }

    pub fn index(&self) -> u32 {
        self.data.index
    }
}

fn provider() -> &'static SystemFontProvider {
    static PROVIDER: OnceLock<SystemFontProvider> = OnceLock::new();
    PROVIDER.get_or_init(SystemFontProvider::new)
}

/// Starts enumerating the installed fonts on a background thread (a few hundred milliseconds)
/// so that [`hangul`] does not wait later. Cheap; called when a window opens.
pub fn prefetch() {
    provider();
}

/// An installed font that has Hangul, or `None` when there is none. The first call waits
/// for the enumeration [`prefetch`] started.
pub fn hangul() -> Option<&'static Face> {
    static HANGUL: OnceLock<Option<Face>> = OnceLock::new();
    HANGUL
        .get_or_init(|| {
            let request = FallbackRequest {
                cluster: "한",
                family: &FontFamily::Proportional,
            };
            provider().font_for(&request).map(|found| Face {
                name: found.name,
                data: found.data,
            })
        })
        .as_ref()
}

/// The installed face a window draws Hangul in: the one the system font provider gives the
/// skin's monospace family — the cells' — for `한` (on the owner's laptop, KDE in ko_KR, Noto
/// Sans Mono CJK KR); `None` where there is none. The first call waits for the enumeration
/// [`prefetch`] started.
pub fn window_hangul() -> Option<&'static Face> {
    static WINDOW_HANGUL: OnceLock<Option<Face>> = OnceLock::new();
    WINDOW_HANGUL
        .get_or_init(|| {
            let request = FallbackRequest {
                cluster: "한",
                family: &FontFamily::Monospace,
            };
            provider().font_for(&request).map(|found| Face {
                name: found.name,
                data: found.data,
            })
        })
        .as_ref()
}

/// A window's fonts, before its first frame: the skin's ([`chrome::install`]), then `hangul` —
/// the face the system font provider gives ([`window_hangul`]; a test's stand-in) — pinned
/// ([`pin_hangul`]). The shell sets every window up with it (`gui::attempt`), and so do the tests
/// that lay out what a window shows.
pub fn install_window(ctx: &eframe::egui::Context, hangul: Option<&Face>) {
    chrome::install(ctx);
    if let Some(face) = hangul {
        pin_hangul(ctx, face);
    }
}

/// Puts `face` into a window's two families after the skin's faces and before the fallbacks
/// eframe adds as the window meets characters, at [`hangul_tweak`]: every Hangul glyph of the
/// window, the cells' and egui's own, is that face on one baseline (a provider asked again for
/// it later finds it installed under the same name).
pub fn pin_hangul(ctx: &eframe::egui::Context, face: &Face) {
    use eframe::egui::{FontInsert, FontPriority, InsertFontFamily};
    ctx.add_font(FontInsert {
        name: face.name.clone(),
        data: face.data.clone().tweak(hangul_tweak(face)),
        families: [FontFamily::Monospace, FontFamily::Proportional]
            .map(|family| InsertFontFamily {
                family,
                priority: FontPriority::Lowest,
            })
            .to_vec(),
    });
}

/// The syllables a face's Hangul ink is measured on: the deep and the tall of each vowel's
/// shape and the finals (뷁, 릏, 쀍, 훿, …), and the jamo ㅇ, whose round is the lowest.
const INK_SAMPLE: &str = "한글구뷁릏값궯쀍훿됐힣ㅇ";

/// Where `face`'s Hangul sits in a cell's row: the em of the Latin ([`chrome::FONT_SIZE`]), as
/// code editors draw it, on a baseline of its own lifted by whole points until the ink of
/// [`INK_SAMPLE`] keeps a point clear of the row's foot at 1 and 2 pixels per point — one lift
/// for the face, not one per syllable; scaled down only where that ink is taller than the row
/// less the point.
///
/// egui puts a face that is not its family's first at its ascent plus half of what the row
/// (`CELL.y`, the first face's) and its own line differ by, each rounded to 1/32 point, the
/// baseline on a whole pixel (epaint 0.37 `font_face.rs:596-624`, `text_layout.rs:1100-1112`):
/// Noto Sans CJK's line (1.448 em) centred so puts 구's foot under the next row (the owner's
/// laptop, 2026-11-30), and a lift of a point brings it back; WenQuanYi Zen Hei and Apple SD
/// Gothic Neo keep theirs.
pub fn hangul_tweak(face: &Face) -> eframe::egui::FontTweak {
    use ab_glyph::Font as _;
    use chrome::{CELL, FONT_SIZE};
    let plain = eframe::egui::FontTweak::default();
    let Ok(font) = ab_glyph::FontRef::try_from_slice_and_index(face.bytes(), face.index()) else {
        return plain;
    };
    let Some(em) = font.units_per_em() else {
        return plain;
    };
    // Over and under the baseline, in units: the sample's highest and lowest ink.
    let (over, under) = (INK_SAMPLE.chars())
        .filter_map(|c| font.outline(font.glyph_id(c)))
        .fold((0.0f32, 0.0f32), |(over, under), o| {
            (over.max(o.bounds.min.y), under.max(-o.bounds.max.y))
        });
    if over <= 0.0 {
        return plain;
    }
    let room = CELL.y - 1.0;
    let scale = (room / ((over + under) * FONT_SIZE / em)).min(1.0);
    let size = FONT_SIZE * scale;
    let ui = |units: f32| (units * size / em * 32.0).round() / 32.0;
    let (ascent, descent) = (ui(font.ascent_unscaled()), ui(font.descent_unscaled()));
    let baseline = ascent + 0.5 * (CELL.y - (ascent - descent + ui(font.line_gap_unscaled())));
    let lift = [1.0f32, 2.0]
        .map(|ppp| (baseline * ppp).round() / ppp + under * size / em - room)
        .into_iter()
        .fold(0.0f32, f32::max)
        .ceil();
    eframe::egui::FontTweak {
        scale,
        y_offset: 0.0 - lift,
        ..plain
    }
}

/// egui's built-in proportional font — always there; it has no Hangul.
pub fn fallback() -> &'static Face {
    static FALLBACK: OnceLock<Face> = OnceLock::new();
    FALLBACK.get_or_init(|| {
        let defs = FontDefinitions::default();
        let name = defs.families[&FontFamily::Proportional][0].clone();
        let data = defs.font_data[&name].as_ref().clone();
        Face { name, data }
    })
}

#[cfg(test)]
mod tests;
