//! X1a's window (10 §14 TS-8, §15): the list, the title, status and F-key rows in cells, today's
//! egui panes hosted at cell rects. The spike's three Q1 checks — what each pane paints stays in
//! its rect through a resize, and the tree's too; the keyboard moves between the grid's list and
//! egui's fields, dialogs and the viewer; Tab and clicks move it to and from the git panel — and
//! the cells themselves: the bar on a Hangul name in every cell, wide glyphs on whole cells, the
//! rename field in its row, clicks and double clicks on cell rows.

use super::*;
use crate::remote::treefs::{Budget, Disk, FsStat, Listing, Live, Mounts, Resolved};
use crate::tree::watchdog::{Pool, Timing};

/// The central area's grid on a `w`×`h` window: under the title row, above the status and F-key
/// rows, a cell each.
fn grid(w: f32, h: f32) -> Grid {
    let rows = Rect::from_min_max(Pos2::new(0.0, CELL), Pos2::new(w, h - 2.0 * CELL));
    Grid::over(rows)
}

const CELL: f32 = chrome::CELL.y;

/// The two sides of `g` in points.
fn sides(g: &Grid) -> [Rect; 2] {
    cells::halves(g.all()).map(|s| g.rect(s))
}

/// What the last pass drew out of its place: every text, rectangle, line, arc and picture that
/// can be seen, and every row of cells, lies in one of the window's parts — the title row, a
/// side, the rows below the grid — and a text in a side is drawn under a clip inside that side.
/// Each one that does not, said.
fn strays(fx: &Fx, size: Vec2, sides: [Rect; 2]) -> Vec<String> {
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    let title = Rect::from_min_max(Pos2::ZERO, Pos2::new(size.x, CELL));
    let below = Rect::from_min_max(Pos2::new(0.0, sides[0].bottom()), screen.max);
    let parts = [title, sides[0], sides[1], below];
    let mut out = vec![];
    let mut check = |what: String, seen: Rect, clip: Option<Rect>| {
        if !seen.is_positive() || seen.area() < 0.5 {
            return;
        }
        let hit: Vec<usize> = (0..4)
            .filter(|&i| parts[i].intersect(seen).area() >= 0.5)
            .collect();
        match (hit.as_slice(), clip) {
            (&[i @ (1 | 2)], Some(clip)) => {
                if !parts[i].expand(0.5).contains_rect(clip.intersect(screen)) {
                    out.push(format!("{what} in side {} under clip {clip:?}", i - 1));
                }
            }
            ([_], _) => {}
            _ => out.push(format!("{what} at {seen:?} spans the parts {hit:?}")),
        }
    };
    for (bounds, clip, text) in fx.drv.texts() {
        let seen = bounds.intersect(clip).intersect(screen);
        check(format!("the text {text:?}"), seen, Some(clip));
    }
    // A frame of nothing (egui's panels paint one: no fill, no line) is not seen.
    let seen = |&(_, fill, line): &(Rect, egui::Color32, f32)| fill.a() > 0 || line > 0.0;
    for (r, fill, _) in fx.drv.rects().into_iter().filter(seen) {
        check(format!("a rect in {fill:?}"), r.intersect(screen), None);
    }
    for ([a, b], color) in fx.drv.segments() {
        let line = Rect::from_two_pos(a, b).expand(0.25);
        check(format!("a line in {color:?}"), line.intersect(screen), None);
    }
    for r in fx.drv.strokes().into_iter().chain(fx.drv.pictures()) {
        check("an arc or a picture".to_string(), r.intersect(screen), None);
    }
    for (r, text) in fx.drv.column(screen) {
        check(format!("the cells {text:?}"), r, None);
    }
    out
}

/// [`strays`] at the window's size and its grid's sides — none — and, as the negative control,
/// with the sides' shared edge a cell to the left: the list's right border then spans two parts.
fn each_in_its_place(fx: &Fx, w: f32, h: f32) {
    let g = grid(w, h);
    let size = Vec2::new(w, h);
    let [left, right] = sides(&g);
    let strays_here = strays(fx, size, [left, right]);
    assert!(strays_here.is_empty(), "{w}x{h}: {strays_here:#?}");
    let edge = Vec2::new(chrome::CELL.x, 0.0);
    let moved = [
        Rect::from_min_max(left.min, left.max - edge),
        Rect::from_min_max(right.min - edge, right.max),
    ];
    assert!(
        !strays(fx, size, moved).is_empty(),
        "{w}x{h}: the check sees what crosses an edge"
    );
}

/// A text preview of the file `name` at `side`: exactly one layer of cells over all of the side —
/// its host's frame (X3-preview), single-lined, `name` in its top border — and every other layer
/// there, the preview's own, inside that frame (a cell in from the side); its cells seen there,
/// not blanks alone; nothing of the list's (its `Name` head) in any of them.
fn preview_cells_inside(fx: &Fx, side: Rect, name: &str) {
    let inside = Rect::from_min_max(side.min + chrome::CELL, side.max - chrome::CELL);
    let layers = cells::layers(&fx.drv.ctx);
    let framed: Vec<usize> = (0..layers.len())
        .filter(|&i| layers[i].rect(layers[i].buf.area) == side)
        .collect();
    assert_eq!(framed.len(), 1, "one layer over all of the side: its frame");
    let frame = &layers[framed[0]];
    let a = frame.buf.area;
    assert_eq!(frame.buf[(a.left(), a.top())].symbol(), "┌", "single-lined");
    let top = cells::row_text(&frame.buf, a.top()).0;
    assert!(
        top.contains(name),
        "{name} in the frame's top border: {top:?}"
    );
    for (i, l) in layers.iter().enumerate() {
        let r = l.rect(l.buf.area);
        if r.intersect(side).area() <= 0.0 {
            continue;
        }
        if i != framed[0] {
            assert!(
                inside.expand(0.5).contains_rect(r),
                "{r:?} out of {inside:?}"
            );
        }
        for y in l.buf.area.top()..l.buf.area.bottom() {
            let text = cells::row_text(&l.buf, y).0;
            assert!(
                !text.contains("Name"),
                "the list's head on the preview's side: {text:?}"
            );
        }
    }
    let seen = cells_in(fx, inside);
    assert!(
        seen.iter().any(|(_, text)| !text.trim().is_empty()),
        "the preview's rows in cells, seen inside the frame: {} rows, all blank",
        seen.len()
    );
}

/// The rows of cells inside `area`, as the column query reads them.
fn cells_in(fx: &Fx, area: Rect) -> Vec<(Rect, String)> {
    fx.drv.column(area)
}

impl Fx {
    /// The bar rests, the side opposite follows.
    fn rested(&mut self) {
        self.drv.idle(&mut self.b, 12);
        self.settle();
        self.drv.idle(&mut self.b, 2);
    }

    /// The window is `w`×`h` points from now on.
    fn sized(&mut self, w: f32, h: f32) {
        self.drv.resize(w, h);
        self.drv.idle(&mut self.b, 3);
        self.settle();
    }
}

/// Q1 (TS-8): the list is cells over its whole side, the preview at the other side's cells —
/// a text preview's rows cells inside its host's frame of cells (X3-text, X3-preview) — and
/// nothing either paints leaves its side — at 1000×700, at sizes off the cell grid, with a hex
/// preview wider than a narrow side, and with the tree (the spike had no check for it).
#[test]
fn q1_panes_on_cell_rects_clip_there_and_follow_a_resize() {
    let mut fx = fixture();
    fx.select("notes.txt");
    fx.rested();
    let [left, right] = sides(&grid(1000.0, 700.0));
    // The list: a row of cells per row of its side, each the side's width.
    let list = cells_in(&fx, left);
    assert_eq!(list.len(), 40, "{list:?}");
    assert!(list.iter().all(|(r, _)| r.width() == left.width()));
    // The preview at the right side's cells: its rows cells inside its host's frame (cells, a
    // cell in from the side), none of the list's.
    assert_eq!(panes(&fx), [left, right]);
    preview_cells_inside(&fx, right, "notes.txt");
    let line = fx.drv.find_text("plain notes").expect("the previewed text");
    assert!(right.contains_rect(line), "{line:?} inside {right:?}");
    each_in_its_place(&fx, 1000.0, 700.0);
    // The keys are the list's: the preview takes none.
    fx.key(Key::ArrowDown);
    assert_eq!(fx.current(), "photo.png");
    // Tab: the right list in cells; a file under its bar previews on the left.
    fx.key(Key::Tab);
    fx.select("main.rs");
    fx.rested();
    assert_eq!(fx.b.active, 1);
    preview_cells_inside(&fx, left, "main.rs");
    assert_eq!(cells_in(&fx, right).len(), 40);
    each_in_its_place(&fx, 1000.0, 700.0);
    // Sizes off the grid: both sides on whole cells, the pane following its side.
    for (w, h) in [(803.0, 487.0), (641.0, 333.0), (1000.0, 700.0)] {
        fx.sized(w, h);
        let g = grid(w, h);
        let [l, r] = sides(&g);
        assert_eq!(panes(&fx), [l, r], "{w}x{h}");
        let rows = cells_in(&fx, r);
        assert_eq!(rows.len(), usize::from(g.rows), "{w}x{h}");
        each_in_its_place(&fx, w, h);
    }
    // The hex preview (rows wider than a narrow side) stays in its side too.
    fx.sized(641.0, 333.0);
    fx.select("data.bin");
    fx.rested();
    each_in_its_place(&fx, 641.0, 333.0);
    // The tree in place of the active list, the other side a snapshot of its list in cells.
    fx.key(Key::F9);
    fx.settle();
    let _tree = tree_at_root(&mut fx);
    fx.key(Key::F10);
    fx.settle();
    assert!(fx.b.tree.is_some(), "F10 opened the tree");
    let g = grid(641.0, 333.0);
    let [l, r] = sides(&g);
    let tree = cells_in(&fx, r);
    assert_eq!(
        tree.len(),
        usize::from(g.rows),
        "the tree's cells: {tree:?}"
    );
    assert!(tree.iter().all(|(at, _)| at.width() == r.width()));
    assert!(!cells_in(&fx, l).is_empty(), "the other side's list");
    each_in_its_place(&fx, 641.0, 333.0);
    fx.sized(1000.0, 700.0);
    each_in_its_place(&fx, 1000.0, 700.0);
}

/// The real disk with the home at `home` (the tree opens there, never in the real home).
struct HomeAt {
    real: Arc<dyn Disk>,
    home: String,
}

impl Disk for HomeAt {
    fn list(
        &self,
        path: &str,
        budget: Option<Budget>,
        full: bool,
        guard: &[String],
        live: &Live,
    ) -> std::io::Result<Listing> {
        self.real.list(path, budget, full, guard, live)
    }

    fn resolve(&self, path: &str) -> std::io::Result<Resolved> {
        self.real.resolve(path)
    }

    fn home(&self) -> std::io::Result<Resolved> {
        self.real.resolve(&self.home)
    }

    fn mounts(&self) -> std::io::Result<Mounts> {
        self.real.mounts()
    }

    fn statvfs(&self, path: &str) -> std::io::Result<FsStat> {
        self.real.statvfs(path)
    }
}

/// The pool the tree's reads run on, shut down with the test.
struct TreePool(Pool);

impl Drop for TreePool {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// The browser's tree reads the fixture's folder as the home, on a pool of its own.
fn tree_at_root(fx: &mut Fx) -> TreePool {
    static N: AtomicU64 = AtomicU64::new(0);
    let host = format!("x1a-{}", N.fetch_add(1, Ordering::Relaxed));
    let disk: Arc<dyn Disk> = Arc::new(HomeAt {
        real: LocalFs::disk(),
        home: fx.root.clone(),
    });
    let pool = Pool::new(Timing::default());
    let p = pool.clone();
    let connect: TreeConnect =
        Arc::new(move |_: &AtomicBool| Ok((LocalFs::tree_with(disk.clone(), p.clone()), None)));
    fx.b.set_tree_connect(connect, &host);
    TreePool(pool)
}

/// Q1 (TS-8): the keyboard moves between the grid's list and egui — F2's field in the row's
/// cells, F7's dialog over the grid, the viewer at all of it (its keys its own; the hex viewer's
/// Go to field keeps its Esc) — and a click on a cell row puts the bar there, a double click
/// opens it. Each with its negative control: the key a field or a dialog took jumps once it is
/// gone, a click a row lower puts the bar on that row, and a second click on another row opens
/// nothing.
#[test]
fn q1_the_keyboard_moves_between_the_grid_and_egui_fields_dialogs_and_the_viewer() {
    let mut fx = fixture();
    let g = grid(1000.0, 700.0);
    let [left, _] = sides(&g);
    fx.select("main.rs");
    let name = fx.drv.find_text("main").expect("main's cells");
    let band = Rect::from_x_y_ranges(left.x_range(), name.y_range());
    // F2: the field in the row's cells inside the grid's list (egui's editing, X1b).
    fx.key(Key::F2);
    assert_eq!(fx.b.ops.renaming(), Some("main.rs"));
    assert!(fx.drv.ctx.text_edit_focused(), "the field has the typing");
    let field = fx.drv.find_text("main.rs").expect("the field's text");
    assert!(band.contains_rect(field), "{field:?} in the row {band:?}");
    fx.typed("z");
    assert_eq!(fx.current(), "main.rs", "typing is the field's, not a jump");
    fx.key(Key::Escape);
    assert_eq!(fx.b.ops.renaming(), None);
    assert!(!fx.drv.ctx.text_edit_focused());
    fx.typed("z");
    assert_eq!(
        fx.current(),
        "zeta.md",
        "the control: without the field, z jumps"
    );
    fx.select("main.rs");
    fx.key(Key::ArrowDown);
    assert_eq!(fx.current(), "notes.txt", "the list has the keyboard back");
    // F7: a dialog over the grid (cells since X1b) holds the keyboard; Esc gives it back.
    fx.key(Key::F7);
    assert!(fx.b.ops.holds_keyboard());
    fx.typed("p");
    assert_eq!(fx.current(), "notes.txt");
    fx.key(Key::Escape);
    assert!(!fx.b.ops.holds_keyboard());
    fx.typed("p");
    assert_eq!(
        fx.current(),
        "photo.png",
        "the control: without the dialog, p jumps"
    );
    fx.select("notes.txt");
    fx.key(Key::ArrowUp);
    assert_eq!(fx.current(), "main.rs");
    // Enter: the text viewer at the central area's cells, no list under it, the title row in
    // cells above it; its keys are its own.
    fx.open("main.rs");
    let in_grid = cells_in(&fx, g.rect(g.all()));
    assert!(
        in_grid.iter().any(|(_, t)| t.contains("Text Viewer")),
        "the viewer in cells"
    );
    for name in ["Name", "photo", "zeta", "Listed"] {
        assert!(
            !in_grid.iter().any(|(_, t)| t.contains(name)),
            "no list under a viewer: {name:?} in {in_grid:?}"
        );
    }
    let title = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, CELL));
    assert_eq!(cells_in(&fx, title).len(), 1, "the title row in cells");
    assert!(
        fx.drv.find_text("Unwrap").is_some(),
        "the viewer's F2 in the F-key row"
    );
    fx.key(Key::F2);
    assert!(fx.drv.find_text("Wrap").is_some(), "the viewer's F2");
    fx.key(Key::ArrowDown);
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none());
    assert_eq!(fx.current(), "main.rs", "the list's bar did not move");
    assert_eq!(cells_in(&fx, left).len(), 40, "the list in cells again");
    // The hex viewer's Go to field inside the hosted viewer: its Esc is the field's.
    fx.open("data.bin");
    fx.key(Key::F6);
    fx.typed("1");
    assert!(fx.drv.ctx.text_edit_focused(), "the Go to field");
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_some(), "the field's Esc did not leave");
    fx.key(Key::Escape);
    assert!(fx.b.viewer.is_none());
    // A click on a cell row puts the bar there; a second one right after opens it — on that
    // row only: a click a row lower is that row's, and a second click on another row opens
    // nothing.
    let beta = fx.drv.find_text("beta").expect("beta's cells").center();
    fx.drv.click(&mut fx.b, beta + Vec2::new(0.0, CELL));
    assert_eq!(fx.current(), ".hidden", "the control: the row below");
    fx.drv.click(&mut fx.b, beta);
    assert_eq!(fx.current(), "beta");
    assert_eq!(fx.b.panels[0].dir, fx.root, "a second click on another row");
    fx.drv.click(&mut fx.b, beta);
    fx.settle();
    assert_eq!(
        fx.b.panels[0].dir,
        format!("{}/beta", fx.root),
        "double click"
    );
}

/// Q1 (TS-8): Tab and clicks move the keyboard between the cell list and the git panel (cells
/// over the right side, X4-graph), and back. The negative controls: Down in the list leaves the
/// git panel's bar, and a click a cell left of the git panel's side is the list's. The cells a
/// git panel's dialog covers are blank in the list too (`Browser::git_covered`), and wide
/// (Cmd/Ctrl+Shift+G) the panel's cells are the whole grid.
#[test]
fn q1_tab_and_clicks_move_the_keyboard_between_the_cell_list_and_the_git_panel() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    let gr = grid(1000.0, 700.0);
    let [left, right] = sides(&gr);
    assert_eq!(panes(&g.fx), [left, right], "the list and the git panel");
    let panel = cells_in(&g.fx, right);
    assert_eq!(
        panel.len(),
        usize::from(gr.rows),
        "the git panel's cells: {panel:?}"
    );
    assert!(panel.iter().all(|(at, _)| at.width() == right.width()));
    assert_eq!(cells_in(&g.fx, left).len(), 40, "the list in cells");
    each_in_its_place(&g.fx, 1000.0, 700.0);
    let list_bar = g.fx.current();
    g.tab_into_git();
    let before = g.panel().view.bar_place();
    g.key(Key::ArrowDown);
    g.settle();
    assert_ne!(g.panel().view.bar_place(), before, "Down moved the git bar");
    assert_eq!(g.fx.current(), list_bar, "and not the list's");
    g.key(Key::Tab);
    g.settle();
    assert!(g.b().git_focused().is_none(), "Tab back to the cell list");
    let git_bar = g.panel().view.bar_place();
    g.key(Key::ArrowDown);
    assert_ne!(g.fx.current(), list_bar, "the list's keys again");
    assert_eq!(
        g.panel().view.bar_place(),
        git_bar,
        "the control: not the git panel's"
    );
    // Clicks: in the git panel the keyboard goes there — not a cell left of its side — and on a
    // cell row of the list, back.
    let beside = Pos2::new(right.left() - chrome::CELL.x / 2.0, right.center().y);
    g.fx.drv.click(&mut g.fx.b, beside);
    g.settle();
    assert!(
        g.b().git_focused().is_none(),
        "the control: a click left of its side"
    );
    g.fx.drv.click(&mut g.fx.b, right.center());
    g.settle();
    assert!(g.b().git_focused().is_some(), "a click in the git panel");
    let up =
        g.fx.drv
            .find_text("..")
            .expect("the list's .. row")
            .center();
    g.fx.drv.click(&mut g.fx.b, up);
    g.settle();
    assert!(g.b().git_focused().is_none(), "a click on the cell list");
    assert_eq!(g.fx.current(), "..");
    // A git panel's dialog over the list: the list's cells under it blank (X4-graph).
    let covered = cells::Cells::new(1, 2, 6, 2);
    let blank = |g: &super::s2::Gx| {
        (cells_in(&g.fx, gr.rect(covered)).iter()).all(|(_, t)| t.trim().is_empty())
    };
    assert!(!blank(&g), "the control: the list's rows there");
    g.panel_mut().view.test_covers = vec![covered];
    g.idle(2);
    assert!(blank(&g), "{:?}", cells_in(&g.fx, gr.rect(covered)));
    g.panel_mut().view.test_covers.clear();
    // Wide: the panel's one layer of cells over all of the grid.
    g.tab_into_git();
    g.with(Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
    g.settle();
    let whole = |g: &super::s2::Gx| {
        (cells::layers(&g.fx.drv.ctx).iter())
            .any(|l| l.buf.area == gr.all() && l.origin == gr.origin)
    };
    assert!(whole(&g), "wide: the grid's cells");
    g.with(Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
    g.settle();
    assert!(!whole(&g), "the control: a side again");
}

/// X4-graph (review round 1): the cells a pinned git panel's dialog covers are blank in the tree
/// beside it (F10; a pinned panel stands beside the tree, 02 §3.1) and in the preview — every
/// side the panel's dialogs stand over (`Browser::git_covered`), as the list's are. The preview
/// beside a pin on the list's own side is a constructed state: the view's rules give a pinned
/// side's other side the list (O3), and the preview blanks them all the same.
#[test]
fn x4_graph_the_tree_and_the_preview_blank_a_git_panels_dialog() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = super::s2::Gx::new(super::s2::small(&git));
    g.wait_for_the_panel();
    let gr = grid(1000.0, 700.0);
    let [left, right] = sides(&gr);
    let blank = |g: &super::s2::Gx, at: Rect| {
        (cells_in(&g.fx, at).iter()).all(|(_, t)| t.trim().is_empty())
    };
    // The tree on the list's side, the panel pinned beside it.
    g.cmd(Key::G);
    g.settle();
    let _tree = tree_at_root(&mut g.fx);
    g.key(Key::F10);
    g.settle();
    assert!(g.b().tree.is_some(), "F10 opened the tree");
    assert_eq!(panes(&g.fx), [left, right]);
    let covered = cells::Cells::new(1, 1, 6, 2);
    assert!(
        !blank(&g, gr.rect(covered)),
        "the control: the tree's rows there"
    );
    g.panel_mut().view.test_covers = vec![covered];
    g.idle(2);
    assert!(
        blank(&g, gr.rect(covered)),
        "{:?}",
        cells_in(&g.fx, gr.rect(covered))
    );
    // The panel's own covers are never handed back to it (round 2): it blanks them as its pass
    // leaves them.
    let i = g.b().git.panel(&g.top()).expect("the panel");
    assert_eq!(g.b().git_covered(&gr, None), [covered]);
    assert!(g.b().git_covered(&gr, Some(i)).is_empty());
    g.panel_mut().view.test_covers.clear();
    g.key(Key::F10);
    g.settle();
    assert!(g.b().tree.is_none());
    // The preview of a text file beside the panel pinned on the list's side.
    g.fx.select("b.txt");
    g.rest();
    let top = g.top();
    g.fx.b.git.pin = Some(view::Pin { side: 0, repo: top });
    g.rest();
    assert!(
        matches!(
            g.shown(),
            [view::Content::Git(_), view::Content::Preview(_)]
        ),
        "{:?}",
        g.shown()
    );
    // On the preview's frame (its host's cells; the text's own cells inside it are the
    // viewer's, which no cover blanks yet — not the list's either).
    let half = gr.cols / 2;
    let covered = cells::Cells::new(half + 1, 0, 4, 1);
    assert!(
        !blank(&g, gr.rect(covered)),
        "the control: the preview's frame there"
    );
    g.panel_mut().view.test_covers = vec![covered];
    g.idle(2);
    assert!(
        blank(&g, gr.rect(covered)),
        "{:?}",
        cells_in(&g.fx, gr.rect(covered))
    );
}

/// The topmost rectangle the last pass filled under `p`: the colour a cell's background is
/// painted in there.
fn background_at(fx: &Fx, p: Pos2) -> Option<egui::Color32> {
    let rects = fx.drv.rects();
    rects
        .iter()
        .rev()
        .find(|(r, _, _)| r.contains(p))
        .map(|r| r.1)
}

/// Where the cell painter drew `glyph` alone, a galley of its own: the glyphs of a text in cells.
fn glyph_at(fx: &Fx, glyph: &str) -> Vec<Pos2> {
    let galleys = fx.drv.galleys().into_iter();
    galleys
        .filter(|(_, g)| g.text() == glyph)
        .map(|(p, _)| p)
        .collect()
}

/// TS-8: the bar on a Hangul name is light red (`ff5555`) in every cell of it — each glyph's two
/// cells, the blank between words — and its glyphs are white, each at its own cell; on the
/// other side's bar, the panel not active, the same name is on black in every cell.
#[test]
fn the_bar_on_a_hangul_name_is_light_red_in_every_cell() {
    let mut fx = fixture();
    let name = "한글 문서 초안.txt";
    std::fs::write(format!("{}/{name}", fx.root), "본문\n").unwrap();
    fx.key(Key::F9);
    fx.b.list(None, fx.root.clone(), None, None);
    fx.settle();
    fx.select(name);
    let at = fx.b.panels[0].highlight;
    fx.b.panels[1].highlight = at;
    fx.drv.idle(&mut fx.b, 2);
    let stem = "한글 문서 초안";
    let hits = fx.drv.texts_starting_with(stem);
    let (on_active, on_idle) = match hits[..] {
        [(a, ref ta), (b, ref tb)] if ta == stem && tb == stem => (a, b),
        _ => panic!("the name on both bars: {hits:?}"),
    };
    // Six Hangul on two cells each and two blanks: 14 cells, from the first inside the frame.
    let [left, right] = sides(&grid(1000.0, 700.0));
    assert_eq!(on_active.left(), left.left() + 8.0);
    assert_eq!(on_idle.left(), right.left() + 8.0);
    assert_eq!(
        (on_active.width(), on_idle.width()),
        (14.0 * 8.0, 14.0 * 8.0)
    );
    let p = chrome::PALETTE;
    assert_eq!(p.bar, egui::Color32::from_rgb(0xff, 0x55, 0x55));
    for (row, back) in [(on_active, p.bar), (on_idle, p.bar_idle)] {
        for k in 0..14 {
            let centre = row.left_center() + Vec2::new(8.0 * k as f32 + 4.0, 0.0);
            assert_eq!(
                background_at(&fx, centre),
                Some(back),
                "cell {k} of {row:?}"
            );
        }
    }
    assert_eq!(
        fx.drv.colors_of(stem),
        Some(vec![p.bar_text]),
        "white glyphs"
    );
    // Each Hangul glyph alone at its first cell's corner, on both sides.
    for (i, glyph) in ["한", "글", "문", "서", "초", "안"].into_iter().enumerate() {
        let cell = [0, 2, 5, 7, 10, 12][i];
        let x = 8.0 * cell as f32;
        let want = [
            Pos2::new(on_active.left() + x, on_active.top()),
            Pos2::new(on_idle.left() + x, on_idle.top()),
        ];
        assert_eq!(glyph_at(&fx, glyph), want, "{glyph}");
    }
}

/// 10 §10: a wide glyph — Hangul, an emoji — takes two whole cells, its second showing nothing,
/// and a name too long for its column is cut a glyph early with "…", never half a glyph.
#[test]
fn wide_glyphs_take_two_whole_cells_and_a_cut_never_halves_one() {
    let mut fx = fixture();
    let song = "\u{1F3B5} 노래.mp3";
    let long = "가나다라마바사아자차카타.txt";
    for file in [song, long] {
        std::fs::write(format!("{}/{file}", fx.root), "x").unwrap();
    }
    fx.b.list(None, fx.root.clone(), None, None);
    fx.settle();
    // The left list's Name column at 1000 points: 21 cells from cell 1, then the gap.
    let rows = |x: u16, w: u16| -> Vec<String> {
        let area = Rect::from_min_max(
            Pos2::new(f32::from(x) * 8.0, 16.0 + 2.0 * CELL),
            Pos2::new(f32::from(x + w) * 8.0, 16.0 + 39.0 * CELL),
        );
        cells_in(&fx, area).into_iter().map(|(_, t)| t).collect()
    };
    let (names, gap) = (rows(1, 21), rows(22, 1));
    let row = |stem: &str| {
        (names.iter())
            .position(|t| t.starts_with(stem))
            .unwrap_or_else(|| panic!("{stem}: {names:?}"))
    };
    // The note and each Hangul two cells, the blank one: read a cell at a time, a wide glyph's
    // second cell shows nothing.
    let y = row("\u{1F3B5}");
    let one = |x: u16| rows(x, 1)[y].clone();
    let cells: Vec<String> = (1..8).map(one).collect();
    assert_eq!(cells, ["\u{1F3B5}", "", " ", "노", "", "래", ""]);
    assert_eq!(gap[y], " ");
    // Twelve Hangul (24 cells) in 21: ten of them and "…", on the column's last cell.
    let y = row("가나");
    assert_eq!(names[y], "가나다라마바사아자차…");
    assert_eq!(gap[y], " ", "no glyph's half in the gap");
    // On screen, each glyph at its own cell: the note at cell 1, 노 at cell 4.
    let at = fx
        .drv
        .find_text("\u{1F3B5} 노래")
        .expect("the song's cells");
    assert_eq!(glyph_at(&fx, "노")[0], at.min + Vec2::new(24.0, 0.0));
    assert_eq!(glyph_at(&fx, "\u{1F3B5}")[0], at.min);
}

/// F2's field stays a working field in its row of cells: over the Name and Ext columns, the
/// name in it; typed into, Enter renames the file and the cells show the new name.
#[test]
fn the_rename_field_is_a_field_in_its_row_of_cells() {
    let mut fx = fixture();
    fx.select("notes.txt");
    let cells = fx.drv.find_text("notes").expect("the name's cells");
    fx.key(Key::F2);
    assert_eq!(fx.b.ops.renaming(), Some("notes.txt"));
    let field = fx.drv.find_text("notes.txt").expect("the field's text");
    assert_eq!(field.min, cells.min, "the field's text where the name was");
    // Over Name (21 cells) and Ext (5) and the gap between: from cell 1 to cell 28 — the stem
    // `notes` selected in the bar's colour, then black cells to the field's end.
    let bodies: Vec<(Rect, egui::Color32)> = (fx.drv.rects().into_iter())
        .filter(|&(r, _, _)| r.top() == cells.top() && r.height() == CELL)
        .map(|(r, fill, _)| (r, fill))
        .collect();
    let run = |left: f32, right: f32, fill| {
        bodies.contains(&(Rect::from_x_y_ranges(left..=right, cells.y_range()), fill))
    };
    assert!(
        run(8.0, 48.0, chrome::PALETTE.bar) && run(48.0, 28.0 * 8.0, chrome::cga::BLACK),
        "the field over Name and Ext: {bodies:?}"
    );
    fx.drv
        .key(&mut fx.b, Key::A, crate::gui::testkit::command(false));
    fx.typed("memo.txt");
    fx.key(Key::Enter);
    fx.drv
        .until(&mut fx.b, 20, |b| !b.ops.busy() && b.listing.is_empty());
    fx.settle();
    assert_eq!(fx.b.ops.renaming(), None);
    assert!(Path::new(&format!("{}/memo.txt", fx.root)).exists());
    assert_eq!(fx.current(), "memo.txt");
    // The list's Name column: the new name, not the old one.
    let [left, _] = sides(&grid(1000.0, 700.0));
    let names: Vec<String> = cells_in(&fx, Rect::from_x_y_ranges(8.0..=176.0, left.y_range()))
        .into_iter()
        .map(|(_, t)| t.trim_end().to_string())
        .collect();
    assert!(names.iter().any(|t| t == "memo"), "{names:?}");
    assert!(!names.iter().any(|t| t == "notes"), "{names:?}");
}

// ---------------------------------------------------------------------------------------------
// F-menu-own: the list beside a git panel whose menu choice opens a dialog in the pass that
// chose it. The list, left of the panel, is painted before the panel's draw knows that dialog.

/// A folder of the small fixture with a long Hangul name: the list's frame title, the folder's
/// path cut from its start, is Hangul glyphs from its `…` to its end.
const HANGUL: &str = "가나다라마바사아자차카타파하가나다라마바사아자차카타파하";

/// The browser on [`HANGUL`] in the small fixture, `w`×320 points — at 1000 the Tag dialog's box
/// stands from the list's column 23, half over one of the title's glyphs — the git panel on the
/// right, the keyboard in it, its bar on `third`.
fn on_hangul_folder(git: &Path, w: f32) -> super::s2::Gx {
    let repo = super::s2::small(git);
    repo.write(&format!("{HANGUL}/x.txt"), "x\n");
    let mut g = super::s2::Gx::at(repo, Some(HANGUL));
    g.fx.sized(w, 320.0);
    g.ready_in_git();
    g.bar_to("third");
    g
}

/// The frame of the last modal box the pass just run in `ctx` painted in cells (egui's
/// `Foreground` order) but the one over `menu` (its box and shadow; none: any): as it stood on
/// screen.
fn painted_frame(ctx: &egui::Context, menu: &[cells::Cells]) -> Option<cells::Cells> {
    let menu = menu.iter().copied().reduce(|a, c| a.union(c));
    let layers = cells::layers(ctx);
    let l = (layers.iter().rev())
        .find(|l| l.layer.order == egui::Order::Foreground && Some(l.buf.area) != menu)?;
    let a = l.buf.area;
    Some(cells::Cells::new(
        a.x,
        a.y,
        a.width.checked_sub(2)?,
        a.height.checked_sub(1)?,
    ))
}

/// The list's cells on the left side of `gr` in the pass just run in `ctx`: its own layer, and
/// that layer with what was painted over it later in the pass ([`cells::with_later`]).
fn list_layers(ctx: &egui::Context, gr: &Grid) -> (Arc<cells::Layer>, cells::Layer) {
    let left = cells::halves(gr.all())[0];
    let layers = cells::layers(ctx);
    let at = (layers.iter())
        .position(|l| l.buf.area == left && l.origin == gr.origin)
        .expect("the list's cells over its side");
    (layers[at].clone(), cells::with_later(&layers, at))
}

/// What `list` holds under the box `frame` and its shadow: the cells with a glyph, as
/// (x, y, glyph), and the rows where a wide glyph's first cell stands just left of the box, its
/// second under it (the window would show that glyph's first half).
fn under_box(list: &cells::Layer, frame: cells::Cells) -> (Vec<(u16, u16, String)>, Vec<u16>) {
    let seen = list.seen();
    let a = list.buf.area;
    let at = |x: u16, y: u16| &seen[usize::from(y - a.y)][usize::from(x - a.x)];
    let mut covers = vec![frame];
    covers.extend(crate::gui::browser::ops::dialog::shadow_of(frame));
    let mut glyphs = Vec::new();
    for c in covers.iter().map(|c| c.intersection(a)) {
        for y in c.top()..c.bottom() {
            for x in c.left()..c.right() {
                if !at(x, y).symbol.trim().is_empty() {
                    glyphs.push((x, y, at(x, y).symbol.clone()));
                }
            }
        }
    }
    let rows = frame.intersection(a);
    let inside = frame.x > a.x && frame.x <= a.right();
    let halves = (rows.top()..rows.bottom())
        .filter(|&y| inside && cells::width(&at(frame.x - 1, y).symbol) == 2)
        .collect();
    (glyphs, halves)
}

/// Where the window's painting and the terminal's screen (`term::compose` of the pass's layers)
/// differ in the cell just left of the box `frame` (on `gr`) on each of its rows, as (row, the
/// window's glyph, the terminal's). The window shows there the last layer at `gr`'s origin, in
/// egui's painting order (its order, then the calls'), whose cell has a colour of its own inside
/// its clip — the first half of a glyph whose second the box covers, unless it was blanked; the
/// terminal erases such a glyph whole. In the box itself both show the box.
fn edge_unlike_screen(ctx: &egui::Context, gr: &Grid, frame: cells::Cells) -> Unlike {
    let Some(x) = frame.x.checked_sub(1) else {
        return Vec::new();
    };
    let layers = cells::layers(ctx);
    let r = ctx.content_rect();
    let (cols, rows) = ((r.width() / CELL_X) as u16, (r.height() / CELL) as u16);
    let screen = crate::gui::term::compose(ctx, &layers, cols, rows).buf;
    let shown = cells::Layer {
        origin: Pos2::ZERO,
        layer: egui::LayerId::background(),
        clip: r,
        buf: screen,
        caret: None,
    }
    .seen();
    let mut order: Vec<(usize, &Arc<cells::Layer>)> = layers.iter().enumerate().collect();
    order.sort_by_key(|&(k, l)| (l.layer.order, k));
    let (ox, oy) = ((gr.origin.x / CELL_X) as u16, (gr.origin.y / CELL) as u16);
    let mut unlike = Vec::new();
    for y in frame.top()..frame.bottom() {
        let at = cells::Position::new(x, y);
        let window = (order.iter().rev())
            .find_map(|(_, l)| {
                let a = l.buf.area;
                let centre = l.rect(cells::Cells::new(x, y, 1, 1)).center();
                if l.origin != gr.origin || !a.contains(at) || !l.clip.contains(centre) {
                    return None;
                }
                let s = &l.seen()[usize::from(y - a.y)][usize::from(x - a.x)];
                s.bg.map(|_| s.symbol.clone())
            })
            .unwrap_or_default();
        let terminal = shown[usize::from(y + oy)][usize::from(x + ox)]
            .symbol
            .clone();
        if window.trim() != terminal.trim() {
            unlike.push((y, window, terminal));
        }
    }
    unlike
}

const CELL_X: f32 = chrome::CELL.x;

/// Enter as one pass's events.
fn enter() -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .to_vec()
}

/// The list on the left, the git panel on the right with a commit's menu up, then Enter on its
/// first item in one pass: that item's dialog shows in that pass, and the list is blank under its
/// box and its shadow there — no text of the list's, and no Hangul glyph of a name half under
/// the box's left column, so the window paints beside the box what the terminal shows. A side
/// drawn after the panel reads the panel's covers with that dialog in them
/// (`Browser::git_covered`).
#[test]
fn f_menu_own_the_list_is_blank_under_a_dialog_a_menu_choice_opens() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = on_hangul_folder(&git, 1000.0);
    g.key(Key::F10);
    g.settle();
    let gr = grid(1000.0, 320.0);
    let menu = g.b().git_covered(&gr, None);
    assert!(!menu.is_empty() && g.view().draft().is_none(), "the menu");
    g.fx.drv.frame(&mut g.fx.b, enter(), Modifiers::NONE);
    assert!(
        g.view().draft().is_some(),
        "a dialog: {:?}",
        g.view().draft()
    );
    let frame = painted_frame(&g.fx.drv.ctx, &menu).expect("drawn in the pass that chose it");
    let (own, list) = list_layers(&g.fx.drv.ctx, &gr);
    let (_, straddled) = under_box(&own, frame);
    let rows: Vec<String> = (0..gr.rows)
        .map(|y| cells::row_text(&own.buf, y).0)
        .collect();
    assert!(
        !straddled.is_empty(),
        "the control: a Hangul glyph half under the box's left column {frame:?} in the list's own painting: {rows:#?}"
    );
    let unlike = edge_unlike_screen(&g.fx.drv.ctx, &gr, frame);
    assert_eq!(unlike, [], "the window beside the box, unlike the screen");
    assert_eq!(
        under_box(&list, frame),
        (vec![], vec![]),
        "left under {frame:?}"
    );
    let mut opened = vec![frame];
    opened.extend(crate::gui::browser::ops::dialog::shadow_of(frame));
    assert_eq!(
        g.b().git_covered(&gr, None),
        opened,
        "what a side drawn after it reads"
    );
}

/// Under `term::Backend` (125×20, recording on): the panel's menu opened in a printed burst, then
/// Enter in the next. In the pass the dialog is first painted, the browser kept the list's cells
/// and the panel blanked them: the recorded list is blank under the dialog, and the cells beside
/// its box are what the screen (`term::compose`) shows. The screen alone could not tell: it lays
/// the box over the list and erases a glyph the box half covers whatever the list held.
#[test]
fn f_menu_own_the_backend_s_list_is_blanked_under_the_dialog_and_matches_its_screen() {
    use crossterm::event::{Event as CEvent, KeyCode, KeyEvent, KeyModifiers};
    use std::collections::VecDeque;
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let mut g = on_hangul_folder(&git, 1000.0);
    let press = |code| CEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let bursts: VecDeque<Vec<CEvent>> = [
        vec![CEvent::FocusGained],
        vec![CEvent::FocusGained],
        vec![press(KeyCode::F(10))],
        vec![press(KeyCode::Enter)],
    ]
    .into();
    let tty = Paced {
        bursts,
        now: VecDeque::new(),
        asked: 0,
    };
    let ctx = egui::Context::default();
    chrome::install(&ctx);
    let mut backend = crate::gui::term::Backend::new(tty, std::io::sink(), ctx, true);
    let top = g.top();
    let mut win = Watched {
        b: &mut g.fx.b,
        top,
        gr: grid(1000.0, 320.0),
        menu: Vec::new(),
        first: None,
    };
    let mut no_switch =
        |_: &mut crate::gui::term::Backend<Paced, std::io::Sink>| panic!("no switch in this test");
    let end = backend.run(&mut win, &mut no_switch).expect("the run");
    assert_eq!(end, crate::gui::term::End::Signal(libc::SIGTERM));
    let (control, left, unlike) = win.first.expect("the dialog was painted");
    assert!(
        !control.1.is_empty(),
        "the control: a glyph half under the box's left column"
    );
    assert_eq!(unlike, [], "beside the box, unlike the screen");
    assert_eq!(left, (vec![], vec![]), "left under the dialog");
}

/// The window's width for the right click's test: the menu's box then stands half over one of
/// the list title's glyphs.
const RIGHT_CLICK_WIDTH: f32 = 1008.0;

/// The list on the left, the git panel on the right with no box up, then a right click on a
/// graph row in one pass: the row's menu opens in the panel's draw, after the list was painted
/// with no cover for it. In that pass the window paints beside the menu's box what the terminal
/// shows — the list title's Hangul glyph half under the box's left column goes whole — and the
/// list is blank under the box and its shadow (F-menu-own, the right-click sibling).
#[test]
fn f_menu_own_a_right_clicks_menu_stands_over_the_list_blanked() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let w = RIGHT_CLICK_WIDTH;
    let mut g = on_hangul_folder(&git, w);
    let gr = grid(w, 320.0);
    assert!(g.b().git_covered(&gr, None).is_empty(), "no box up");
    let layers = cells::layers(&g.fx.drv.ctx);
    let hit = (cells::find(&layers, "third").into_iter())
        .find(|h| h.cells.x >= gr.cols / 2)
        .expect("third's row in the panel");
    let at = layers[hit.layer].rect(hit.cells).center();
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let click = vec![Event::PointerMoved(at), button(true), button(false)];
    g.fx.drv.frame(&mut g.fx.b, click, Modifiers::NONE);
    let menu = g.b().git_covered(&gr, None);
    assert!(!menu.is_empty(), "the row's menu opened");
    let frame = painted_frame(&g.fx.drv.ctx, &[]).expect("drawn in the pass of the click");
    assert_eq!(frame, menu[0], "the menu's box");
    let (own, list) = list_layers(&g.fx.drv.ctx, &gr);
    let (_, straddled) = under_box(&own, frame);
    assert!(
        !straddled.is_empty(),
        "the control: a Hangul glyph half under the box's left column {frame:?} in the list's own painting: {:#?}",
        (0..gr.rows).map(|y| cells::row_text(&own.buf, y).0).collect::<Vec<_>>()
    );
    let unlike = edge_unlike_screen(&g.fx.drv.ctx, &gr, frame);
    assert_eq!(unlike, [], "the window beside the menu, unlike the screen");
    assert_eq!(
        under_box(&list, frame),
        (vec![], vec![]),
        "left under {frame:?}"
    );
}

/// The right click's menu again after the line between the panels was dragged (M40-split): the
/// list is as wide as the drag left it, and the cells under the menu's box are blanked on that
/// side, not on half the grid. Some of these widths puts a Hangul glyph of the title half under
/// the box (the control); at each, what the window paints beside it is what the terminal shows.
#[test]
fn f_menu_own_a_menu_opened_after_a_drag_of_the_line_blanks_the_other_side() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let w = RIGHT_CLICK_WIDTH;
    let gr = grid(w, 320.0);
    let mut g = on_hangul_folder(&git, w);
    let button = |at, button, pressed| Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let mut line = gr.cols / 2;
    let mut straddles = 0;
    for to in line + 6..line + 14 {
        let [from, at] = [line, to].map(|x| gr.rect(cells::Cells::new(x, 5, 1, 1)).center());
        let drag = vec![
            Event::PointerMoved(from),
            button(from, PointerButton::Primary, true),
            Event::PointerMoved(at),
            button(at, PointerButton::Primary, false),
        ];
        g.fx.drv.frame(&mut g.fx.b, drag, Modifiers::NONE);
        line = to;
        g.settle();
        let layers = cells::layers(&g.fx.drv.ctx);
        let hit = (cells::find(&layers, "third").into_iter())
            .find(|h| h.cells.x >= line)
            .expect("third's row in the panel");
        let at = layers[hit.layer].rect(hit.cells).center();
        let click = vec![
            Event::PointerMoved(at),
            button(at, PointerButton::Secondary, true),
            button(at, PointerButton::Secondary, false),
        ];
        g.fx.drv.frame(&mut g.fx.b, click, Modifiers::NONE);
        let frame = painted_frame(&g.fx.drv.ctx, &[]).expect("drawn in the pass of the click");
        let layers = cells::layers(&g.fx.drv.ctx);
        let side = cells::Cells::new(0, 0, line, gr.rows);
        let list = (layers.iter())
            .position(|l| l.buf.area == side && l.origin == gr.origin)
            .unwrap_or_else(|| panic!("the list's cells over its {line} columns"));
        let (_, straddled) = under_box(&layers[list], frame);
        straddles += straddled.len();
        let unlike = edge_unlike_screen(&g.fx.drv.ctx, &gr, frame);
        assert_eq!(unlike, [], "{line} columns: beside the menu");
        assert_eq!(
            under_box(&cells::with_later(&layers, list), frame),
            (vec![], vec![]),
            "{line} columns: left under {frame:?}"
        );
        g.key(Key::Escape);
        g.settle();
        assert!(g.b().git_covered(&gr, None).is_empty(), "the menu closed");
    }
    assert!(straddles > 0, "the control: a glyph half under a box");
}

/// The same through Find: the panel's Find open with `t`, then `h`, Esc and F10 in one pass —
/// Find types `h` in the draw, its Esc hands the rest to the graph's keys there, and F10 opens
/// the bar's row's menu in the draw, after the list was painted. The window paints beside the
/// menu's box what the terminal shows, and the list is blank under it.
#[test]
fn f_menu_own_a_menu_after_finds_esc_stands_over_the_list_blanked() {
    let Some(git) = crate::git::history::fixture::git() else {
        return;
    };
    let w = RIGHT_CLICK_WIDTH;
    let mut g = on_hangul_folder(&git, w);
    let gr = grid(w, 320.0);
    g.fx.typed("t");
    g.idle(2);
    assert!(g.b().git_covered(&gr, None).is_empty(), "no box up");
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let events = vec![
        Event::Text("h".into()),
        key(Key::Escape, true),
        key(Key::Escape, false),
        key(Key::F10, true),
        key(Key::F10, false),
    ];
    g.fx.drv.frame(&mut g.fx.b, events, Modifiers::NONE);
    let menu = g.b().git_covered(&gr, None);
    assert!(!menu.is_empty(), "the bar's row's menu opened");
    let frame = painted_frame(&g.fx.drv.ctx, &[]).expect("drawn in the pass of the keys");
    assert_eq!(frame, menu[0], "the menu's box");
    let (own, list) = list_layers(&g.fx.drv.ctx, &gr);
    let (_, straddled) = under_box(&own, frame);
    assert!(
        !straddled.is_empty(),
        "the control: a Hangul glyph half under the box's left column {frame:?}"
    );
    let unlike = edge_unlike_screen(&g.fx.drv.ctx, &gr, frame);
    assert_eq!(unlike, [], "the window beside the menu, unlike the screen");
    assert_eq!(
        under_box(&list, frame),
        (vec![], vec![]),
        "left under {frame:?}"
    );
}

/// A terminal of 125×20 cells sending its bursts back to back, one once the backend has asked
/// three times since the last (its passes done and printed), then ending the run
/// (`tests_x4_dialogs.rs`' stand-in).
struct Paced {
    bursts: std::collections::VecDeque<Vec<crossterm::event::Event>>,
    now: std::collections::VecDeque<crossterm::event::Event>,
    asked: usize,
}

impl crate::gui::term::Tty for Paced {
    fn raw(&mut self, _on: bool) -> std::io::Result<()> {
        Ok(())
    }
    fn size(&mut self) -> std::io::Result<(u16, u16)> {
        Ok((125, 20))
    }
    fn probe(&mut self) -> crate::gui::term::Probed {
        crate::gui::term::Probed::default()
    }
    fn drop_input(&mut self) {}
    fn next(
        &mut self,
        _wait: std::time::Duration,
    ) -> std::io::Result<Option<crossterm::event::Event>> {
        if let Some(ev) = self.now.pop_front() {
            return Ok(Some(ev));
        }
        self.asked += 1;
        assert!(self.asked < 20_000, "the script ran out without an end");
        if self.asked >= 3 {
            if let Some(burst) = self.bursts.pop_front() {
                self.asked = 0;
                self.now.extend(burst);
                return Ok(self.now.pop_front());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        Ok(None)
    }
    fn pending(&mut self) -> std::io::Result<bool> {
        Ok(!self.now.is_empty())
    }
    fn stopped(&self) -> Option<i32> {
        (self.bursts.is_empty() && self.now.is_empty() && self.asked >= 3).then_some(libc::SIGTERM)
    }
}

/// What the list showed under a box ([`under_box`]).
type Under = (Vec<(u16, u16, String)>, Vec<u16>);

/// Where the cells beside a box differ from the screen ([`edge_unlike_screen`]).
type Unlike = Vec<(u16, String, String)>;

/// The browser in the terminal, keeping, for the first pass that painted the dialog the panel's
/// menu choice opened, what the list held under it: in its own painting, and as the pass left it.
struct Watched<'a> {
    b: &'a mut Browser,
    top: String,
    gr: Grid,
    /// The menu's box and shadow, while it was up.
    menu: Vec<cells::Cells>,
    /// What the list held under the dialog (its own painting's, the pass's) and where the cells
    /// beside the box differ from the screen ([`edge_unlike_screen`]).
    first: Option<(Under, Under, Unlike)>,
}

impl crate::gui::Window for Watched<'_> {
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.b.ui(ui);
        let ctx = ui.ctx().clone();
        let git = &self.b.git;
        let Some(i) = git.panel(&self.top) else {
            return;
        };
        if git.panels[i].view.draft().is_none() {
            self.menu = self.b.git_covered(&self.gr, None);
            return;
        }
        if self.first.is_some() || self.menu.is_empty() {
            return;
        }
        if let Some(frame) = painted_frame(&ctx, &self.menu) {
            let (own, list) = list_layers(&ctx, &self.gr);
            let unlike = edge_unlike_screen(&ctx, &self.gr, frame);
            self.first = Some((under_box(&own, frame), under_box(&list, frame), unlike));
        }
    }

    fn ready(&self) -> bool {
        true
    }
}
