//! How the image and media windows show their picture (xtools ssot item 10, owner messages 33, 35;
//! `.prd/08-viewer.md` §4a): contained by default — the whole picture, aspect kept, as large as its
//! room allows, small pictures grown too — or, after `0`, filling the room (the shorter side fills,
//! the longer is cut and can be moved); a free zoom from there, about the pointer (the wheel, a
//! pinch) or about the centre (`+` / `-`), `A` 100 %, and a pan (trackpad scroll, the secondary or
//! middle button's drag — and in full screen the primary's, where there is no rectangle).
//!
//! The picture has two sizes: its *shape*, what is drawn (a video's pixels made as wide as they
//! are shown, turned on its side), and its *source*, what the crop rectangle counts in. The view
//! works in the shape; the [`Map`] it gives maps the screen to the source, so a rectangle lands on
//! the source pixels under any zoom.

use super::Map;
use eframe::egui::{self, PointerButton, Pos2, Rect, Response, Vec2};

/// One `+` or `-`: the scale times or over this.
pub const STEP: f32 = 1.25;
/// The closest a zoom goes: 64 screen points a picture unit.
const MOST: f32 = 64.0;
/// The farthest out: a twentieth, or the fit where that is smaller.
const LEAST: f32 = 0.05;

/// The picture's view. `scale` = screen points per shape unit (`None`: the fit, contain or fill);
/// `center` = the shape point at the room's centre (`None`: the picture's centre).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct View {
    pub scale: Option<f32>,
    pub center: Option<Pos2>,
    /// The fit fills the room (`0`) instead of containing the picture.
    pub fill: bool,
}

/// The scale at which `shape` is contained in `room` (the smaller of the two ratios), or fills
/// it (`fill`: the larger) — no black then, the longer side cut.
pub fn fit_scale(room: Vec2, shape: Vec2, fill: bool) -> f32 {
    let (x, y) = (room.x / shape.x.max(1.0), room.y / shape.y.max(1.0));
    if fill {
        x.max(y)
    } else {
        x.min(y)
    }
}

impl View {
    /// The fit, contain or fill as chosen: no zoom, no pan.
    pub fn fitted(&self) -> bool {
        self.scale.is_none() && self.center.is_none()
    }

    /// The scale in force in `room`.
    pub fn scale_in(&self, room: Vec2, shape: Vec2) -> f32 {
        self.scale
            .unwrap_or_else(|| fit_scale(room, shape, self.fill))
    }

    /// Where the picture is drawn in `panel` (the room).
    pub fn disp(&self, panel: Rect, shape: Vec2) -> Rect {
        let scale = self.scale_in(panel.size(), shape);
        let center = self.center.unwrap_or((shape / 2.0).to_pos2());
        Rect::from_min_size(panel.center() - center.to_vec2() * scale, shape * scale)
    }

    /// The screen ↔ source map of the picture drawn in `panel`: drawn at its `shape`, counted in
    /// its `src` pixels.
    pub fn map(&self, panel: Rect, shape: Vec2, src: Vec2) -> Map {
        Map {
            disp: self.disp(panel, shape),
            src,
        }
    }

    /// `0`: contain ↔ fill, from the fit (the zoom and the pan go).
    pub fn flip_fill(&mut self) {
        *self = View {
            fill: !self.fill,
            ..View::default()
        };
    }

    /// The fit again, contain or fill as it is (the zoom and the pan go).
    pub fn refit(&mut self) {
        *self = View {
            fill: self.fill,
            ..View::default()
        };
    }

    /// `A` (and `1` in a window of its own): 100 % — one picture unit a device pixel, about the
    /// centre.
    pub fn actual(&mut self, room: Vec2, shape: Vec2, pixels_per_point: f32) {
        let to = 1.0 / pixels_per_point.max(0.1);
        let from = self.scale_in(room, shape);
        self.zoom_about(room, shape, to / from, None);
    }

    /// `+` (`steps` > 0) or `-` (< 0): the scale times or over [`STEP`] that many times, about
    /// the centre.
    pub fn step(&mut self, room: Vec2, shape: Vec2, steps: i32) {
        self.zoom_about(room, shape, STEP.powi(steps), None);
    }

    /// The scale times `factor`, the shape point under `about` (an offset from the room's
    /// centre; `None`: the centre) kept where it is.
    pub fn zoom_about(&mut self, room: Vec2, shape: Vec2, factor: f32, about: Option<Vec2>) {
        let fit = fit_scale(room, shape, self.fill);
        let scale = self.scale_in(room, shape);
        let center = self.center.unwrap_or((shape / 2.0).to_pos2());
        // The limits never turn a step around: a picture already past one (a small one
        // contained in a big room is past the closest) stays where it is going that way.
        let next = (scale * factor).clamp(fit.min(LEAST).min(scale), MOST.max(scale));
        let center = match about {
            Some(off) => {
                let under = center + off / scale;
                under - off / next
            }
            None => center,
        };
        self.scale = Some(next);
        self.center = Some(center);
    }

    /// The picture moved by `delta` screen points: where it is bigger than its room (zoomed, or
    /// filling it). A contained picture at its fit has nowhere to go.
    pub fn pan(&mut self, room: Vec2, shape: Vec2, delta: Vec2) {
        if delta == Vec2::ZERO || (self.scale.is_none() && !self.fill) {
            return;
        }
        let scale = self.scale_in(room, shape);
        let center = self.center.unwrap_or((shape / 2.0).to_pos2());
        self.center = Some(center - delta / scale);
    }

    /// The status row's words for the zoom: `83%` and how it fits while it is the fit
    /// (`83% contain`, `120% fill`). `device_per_unit` = device pixels per picture unit.
    pub fn said(&self, device_per_unit: f32) -> String {
        let percent = format!("{:.0}%", device_per_unit * 100.0);
        match (self.fitted(), self.fill) {
            (true, false) => format!("{percent} contain"),
            (true, true) => format!("{percent} fill"),
            (false, _) => percent,
        }
    }
}

/// The pointer's ways of moving the view over `resp` (the room, `panel`): the wheel (a mouse's
/// lines) and a pinch zoom about the pointer; a trackpad's scroll (points) and a drag with the
/// secondary or middle button pan — and the primary's when `primary_pans` (full screen: no
/// rectangle there). Whether the view changed.
pub fn navigate(
    view: &mut View,
    ui: &egui::Ui,
    resp: &Response,
    panel: Rect,
    shape: Vec2,
    primary_pans: bool,
) -> bool {
    let before = *view;
    let room = panel.size();
    let (mut zoom, mut pan) = (1.0f32, Vec2::ZERO);
    if resp.hovered() {
        ui.input(|i| {
            zoom *= i.zoom_delta();
            for event in &i.events {
                if let egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } = event
                {
                    if modifiers.command || modifiers.ctrl {
                        continue; // already in zoom_delta
                    }
                    match unit {
                        egui::MouseWheelUnit::Point => pan += *delta,
                        _ => zoom *= 1.15f32.powf(delta.y),
                    }
                }
            }
        });
    }
    if resp.dragged_by(PointerButton::Secondary)
        || resp.dragged_by(PointerButton::Middle)
        || (primary_pans && resp.dragged_by(PointerButton::Primary))
    {
        pan += resp.drag_delta();
    }
    if zoom != 1.0 {
        let about = resp.hover_pos().map(|p| p - panel.center());
        view.zoom_about(room, shape, zoom, about);
    }
    view.pan(room, shape, pan);
    *view != before
}

/// The keys of the view, in both windows (08 §4a): `0` contain ↔ fill, `A` 100 %, `+` / `-`
/// and Cmd/Ctrl `=` / `-` a step about the centre — and `1` 100 % where `one` (a window of its
/// own: in the browser's viewer 1 is view 1, 08 D12). Shift and Alt variants are other keys, so a
/// plain key here never takes them (`plain_key` would: egui's match ignores Shift and Alt).
/// Whether the view changed.
pub fn keys(ctx: &egui::Context, view: &mut View, room: Vec2, shape: Vec2, one: bool) -> bool {
    if ctx.egui_wants_keyboard_input() {
        return false;
    }
    let before = *view;
    let only = |key: egui::Key| exactly(ctx, key, egui::Modifiers::NONE);
    // `+` is Shift+= on most layouts: egui names it Plus, Shift with it or not; Alt with any of
    // them is another key.
    let plus = step_key(ctx, egui::Key::Plus, false, true)
        | step_key(ctx, egui::Key::Equals, true, true)
        | step_key(ctx, egui::Key::Plus, true, true);
    // `-` needs no Shift on any layout: with it, it is another key (08 §4a).
    let minus = step_key(ctx, egui::Key::Minus, true, false)
        | step_key(ctx, egui::Key::Minus, false, false);
    // A toggle: a key held down flips it once, its auto-repeat is not another press.
    if pressed_once(ctx, egui::Key::Num0, egui::Modifiers::NONE) {
        view.flip_fill();
    }
    if only(egui::Key::A) || (one && only(egui::Key::Num1)) {
        view.actual(room, shape, ctx.pixels_per_point());
    }
    if plus {
        view.step(room, shape, 1);
    }
    if minus {
        view.step(room, shape, -1);
    }
    *view != before
}

/// The view's lines of the key help (F1) in both windows (08 §4a), the displays' — the moves,
/// then the span — after full screen's (17 §4); `one`: 1 is 100 % too (a window of its own).
pub fn key_lines(one: bool) -> Vec<(String, String)> {
    let cmd = super::browser::keys::Mods::Command.prefix();
    let actual = match one {
        true => "A · 1",
        false => "A",
    };
    vec![
        (
            "F".to_string(),
            "Full screen: the picture over the whole screen (F or Esc back)".to_string(),
        ),
        super::display::key_line(),
        super::display::span_line(),
        (
            "0".to_string(),
            "Contain ↔ fill: the whole picture, or the screen filled, the longer side cut"
                .to_string(),
        ),
        (actual.to_string(), "100 %".to_string()),
        (
            format!("+ · - · {cmd}= · {cmd}-"),
            "Zoom in, out about the middle; the wheel or a pinch about the pointer".to_string(),
        ),
        (
            "Right / middle drag".to_string(),
            "Move the picture (a trackpad's scroll too; full screen: any drag)".to_string(),
        ),
    ]
}

/// A zoom step's key, every press of it (a held one steps on): with Cmd/Ctrl or not as
/// `command` says, with Shift only where `shift` lets it (`+` is Shift+= on most layouts),
/// never with Alt.
fn step_key(ctx: &egui::Context, key: egui::Key, command: bool, shift: bool) -> bool {
    ctx.input_mut(|i| {
        let before = i.events.len();
        i.events.retain(|e| {
            !matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. }
                if *k == key
                    && !m.alt
                    && (shift || !m.shift)
                    && (m.command || m.ctrl || m.mac_cmd) == command)
        });
        i.events.len() != before
    })
}

/// [`exactly`] for a toggle (`F`, `0`, `Shift+L`): its auto-repeat while it is held is not a
/// press — it would flip the toggle on and off for as long as the key is down.
pub fn pressed_once(ctx: &egui::Context, key: egui::Key, modifiers: egui::Modifiers) -> bool {
    if ctx.egui_wants_keyboard_input() {
        return false;
    }
    let repeated = ctx.input_mut(|i| {
        let at = i.events.iter().position(|e| {
            matches!(e, egui::Event::Key { key: k, pressed: true, repeat: true, .. } if *k == key)
        });
        at.map(|at| i.events.remove(at)).is_some()
    });
    !repeated && exactly(ctx, key, modifiers)
}

/// `key` pressed with exactly `modifiers` — no Shift or Alt it does not name (egui's own match
/// takes those as well) — and not while a text field has the typing.
pub fn exactly(ctx: &egui::Context, key: egui::Key, modifiers: egui::Modifiers) -> bool {
    if ctx.egui_wants_keyboard_input() {
        return false;
    }
    ctx.input_mut(|i| {
        let at = i.events.iter().position(|e| {
            matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. }
                if *k == key && (m.shift, m.alt, m.command || m.ctrl || m.mac_cmd)
                    == (modifiers.shift, modifiers.alt, modifiers.command || modifiers.ctrl))
        });
        match at {
            Some(at) => {
                i.events.remove(at);
                true
            }
            None => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Vec2 = Vec2::new(1600.0, 900.0);

    fn panel() -> Rect {
        Rect::from_min_size(Pos2::ZERO, ROOM)
    }

    /// A 4:3 picture on 16:9: contain is the smaller ratio (the height fills, black at the
    /// sides), fill the larger (the width fills, the top and bottom cut).
    #[test]
    fn contain_and_fill_of_four_by_three_on_sixteen_by_nine() {
        let shape = Vec2::new(800.0, 600.0);
        assert_eq!(fit_scale(ROOM, shape, false), 1.5);
        assert_eq!(fit_scale(ROOM, shape, true), 2.0);
        let mut view = View::default();
        let disp = view.disp(panel(), shape);
        assert_eq!(disp.height(), 900.0, "contain: the height fills");
        assert_eq!(
            (disp.left(), disp.right()),
            (200.0, 1400.0),
            "black at the sides"
        );
        view.flip_fill();
        let disp = view.disp(panel(), shape);
        assert_eq!(disp.width(), 1600.0, "fill: the width fills");
        assert_eq!(
            (disp.top(), disp.bottom()),
            (-150.0, 1050.0),
            "no black: cut above and below"
        );
        view.flip_fill();
        assert_eq!(view, View::default(), "0 again: contain");
    }

    /// A small picture grows to its room too (the owner's "최대로").
    #[test]
    fn a_small_picture_is_grown_to_its_room() {
        assert_eq!(fit_scale(ROOM, Vec2::new(160.0, 90.0), false), 10.0);
    }

    /// `+` and `-` step about the centre: the centre's picture point stays at the room's centre.
    #[test]
    fn steps_keep_the_centre() {
        let shape = Vec2::new(800.0, 600.0);
        let mut view = View::default();
        view.step(ROOM, shape, 1);
        assert_eq!(view.scale, Some(1.5 * STEP));
        assert_eq!(view.center, Some(Pos2::new(400.0, 300.0)));
        view.step(ROOM, shape, -2);
        assert!((view.scale.unwrap() - 1.5 / STEP).abs() < 1e-5);
        assert_eq!(view.disp(panel(), shape).center(), panel().center());
    }

    /// A zoom about a point keeps the picture point under it where it is.
    #[test]
    fn zoom_about_the_pointer_keeps_its_point() {
        let shape = Vec2::new(800.0, 600.0);
        let mut view = View::default();
        let pointer = Pos2::new(1000.0, 300.0);
        let before = view.map(panel(), shape, shape).to_src(pointer);
        view.zoom_about(ROOM, shape, 3.0, Some(pointer - panel().center()));
        let after = view.map(panel(), shape, shape).to_src(pointer);
        assert!((after - before).length() < 1e-3, "{before:?} → {after:?}");
    }

    /// A contained picture at its fit does not pan; a filling one does, along its cut side.
    #[test]
    fn a_pan_moves_a_picture_bigger_than_its_room() {
        let shape = Vec2::new(800.0, 600.0);
        let mut view = View::default();
        view.pan(ROOM, shape, Vec2::new(50.0, 50.0));
        assert_eq!(view, View::default());
        view.flip_fill();
        view.pan(ROOM, shape, Vec2::new(0.0, 100.0));
        let disp = view.disp(panel(), shape);
        assert_eq!(disp.top(), -50.0, "moved down by 100 points");
    }

    /// The screen → source map under a zoom and a pan of a picture drawn wider than its pixels
    /// (an anamorphic video): the rectangle counts source pixels, the drawing the shape.
    #[test]
    fn the_map_counts_source_pixels_under_zoom_and_pan() {
        // 720×576 pixels shown 4:3 wide (768×576).
        let (src, shape) = (Vec2::new(720.0, 576.0), Vec2::new(768.0, 576.0));
        let mut view = View::default();
        view.zoom_about(ROOM, shape, 2.0, Some(Vec2::new(-200.0, 100.0)));
        view.pan(ROOM, shape, Vec2::new(30.0, -40.0));
        let map = view.map(panel(), shape, src);
        // The source's corners are the drawn picture's corners.
        assert_eq!(map.to_disp(Pos2::ZERO), map.disp.min);
        assert_eq!(map.to_disp(src.to_pos2()), map.disp.max);
        // A point a third across the drawing is a third across the source.
        let p = map.disp.min + map.disp.size() / 3.0;
        let s = map.to_src(p);
        assert!(
            (s.x - 240.0).abs() < 0.01 && (s.y - 192.0).abs() < 0.01,
            "{s:?}"
        );
    }

    /// A small picture contained in a big room is already past the closest zoom (64): `+` from
    /// there never makes it smaller, `-` still steps it down.
    #[test]
    fn a_step_never_goes_the_wrong_way_past_the_limits() {
        let shape = Vec2::new(4.0, 3.0);
        let fit = fit_scale(ROOM, shape, false);
        assert!(fit > MOST, "{fit}");
        let mut view = View::default();
        view.step(ROOM, shape, 1);
        assert!(
            view.scale.unwrap() >= fit,
            "+ shrank it: {fit} → {:?}",
            view.scale
        );
        view.step(ROOM, shape, -1);
        assert!(view.scale.unwrap() < fit, "- steps down: {:?}", view.scale);
    }

    #[test]
    fn the_status_says_the_fit() {
        let mut view = View::default();
        assert_eq!(view.said(0.834), "83% contain");
        view.flip_fill();
        assert_eq!(view.said(1.2), "120% fill");
        view.step(ROOM, Vec2::new(800.0, 600.0), 1);
        assert_eq!(view.said(2.5), "250%");
    }
}
