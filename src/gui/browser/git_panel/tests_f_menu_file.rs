//! F-menu-file's tests: a file row's menu (03 §6.3, §7, §9.2; 10 §9, T17). A terminal whose legacy
//! encoding reads Shift+F3 as a cursor report reaches a file at its revision through F10 on the
//! row — or a right click on it — which holds "File at this revision", asking what Shift+F3 asks,
//! "Version before" and "Diff against the working file", each where what it opens is not none.

use super::tests::{day, fixture_view, oid, Fx, Host};
use super::*;
use crate::git::model::{Change, StatusEntry, StatusState};
use crate::gui::cells::Layer;
use crate::gui::testkit::Driver;
use eframe::egui::Modifiers;
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// Driving and reading.

fn file(letter: char, path: &str, old: Option<&str>) -> FileRow {
    FileRow {
        letter,
        path: path.into(),
        old_path: old.map(Into::into),
        lines: Some((1, 1)),
        lossy: false,
    }
}

/// The merge's details (the fixture's row 1): an added, a modified, a deleted and a renamed file.
fn merge_details() -> Details {
    Details {
        subject: Subject::Row(RowKey::Commit(oid(9))),
        summary: Some(Summary {
            oid: oid(9),
            parents: vec![oid(7), oid(8)],
            author_name: "Ann".into(),
            author_email: "ann@example.com".into(),
            author_time: day(9),
            committer_name: "Ann".into(),
            committer_email: "ann@example.com".into(),
            commit_time: day(9),
            message: "Merge branch 'feature'\n".into(),
        }),
        contains: None,
        groups: vec![FileGroup {
            group: Group::Files,
            files: vec![
                file('A', "new.txt", None),
                file('M', "src/lib.rs", None),
                file('D', "old.txt", None),
                file('R', "b.txt", Some("a.txt")),
            ],
        }],
        error: None,
    }
}

/// The S3 repository with the uncommitted row's files: `s.txt` staged, `u.txt` not staged,
/// `n.txt` untracked and `c.txt` in conflict.
fn dirty() -> crate::git::actions::Repo {
    let mut r = super::tests_s3::repo();
    let changed = |path: &str, staged, unstaged| StatusEntry {
        path: path.into(),
        old_path: None,
        state: StatusState::Changed { staged, unstaged },
        lossy: false,
    };
    let entry = |path: &str, state| StatusEntry {
        path: path.into(),
        old_path: None,
        state,
        lossy: false,
    };
    r.status.entries = vec![
        changed("s.txt", Some(Change::Modified), None),
        changed("u.txt", None, Some(Change::Modified)),
        entry("n.txt", StatusState::Untracked),
        entry("c.txt", StatusState::Conflict("UU".into())),
    ];
    r
}

/// The uncommitted row's details, as the status read gives them.
fn uncommitted_details() -> Details {
    let group = |group, files| FileGroup { group, files };
    Details {
        subject: Subject::Row(RowKey::Uncommitted),
        summary: None,
        contains: None,
        groups: vec![
            group(Group::Conflicts, vec![file('U', "c.txt", None)]),
            group(Group::Staged, vec![file('M', "s.txt", None)]),
            group(Group::NotStaged, vec![file('M', "u.txt", None)]),
            group(Group::Untracked, vec![file('?', "n.txt", None)]),
        ],
        error: None,
    }
}

/// The fixture with `repo` behind it, the pane open on row `row` with `details`, the keyboard in
/// its file list, its bar on `path`.
fn pane_on(repo: crate::git::actions::Repo, row: usize, details: Details, path: &str) -> Fx {
    let mut fx = Fx::new(1000.0, 700.0, fixture_view());
    fx.view_mut().set_repo(repo);
    fx.idle();
    for _ in 0..row {
        fx.press(Key::ArrowDown);
    }
    let asked = fx.press(Key::Enter);
    assert_eq!(asked, [GitAction::Details(details.subject.clone())]);
    fx.view_mut().set_details(details);
    fx.idle();
    for _ in 0..12 {
        if fx.view().pane_file().map(|f| f.path.as_str()) == Some(path) {
            return fx;
        }
        fx.press(Key::ArrowDown);
    }
    panic!("{path} not reached in the pane");
}

/// The merge's pane, its bar on `path`.
fn merge_on(path: &str) -> Fx {
    pane_on(super::tests_s3::repo(), 1, merge_details(), path)
}

/// The uncommitted row's pane, its bar on `path`.
fn uncommitted_on(path: &str) -> Fx {
    pane_on(dirty(), 0, uncommitted_details(), path)
}

/// The layer of cells over exactly `covers` (a dialog's box and its shadow).
fn layer_over(drv: &Driver, covers: &[Cells]) -> Arc<Layer> {
    let area = covers.iter().fold(covers[0], |a, c| a.union(*c));
    cells::layers(&drv.ctx)
        .into_iter()
        .rev()
        .find(|l| l.buf.area == area)
        .unwrap_or_else(|| panic!("no layer of cells over {area:?}"))
}

/// The open menu's rows inside its frame, the frame's lines included.
fn menu_rows(fx: &Fx) -> Vec<String> {
    let menu = fx.view().menu.as_ref().expect("the menu is open");
    let covers = menu.covers(&Grid::over(fx.host.rect));
    let l = layer_over(&fx.drv, &covers);
    let frame = covers[0];
    (frame.top()..frame.bottom())
        .map(|y| {
            let (text, at) = cells::row_text(&l.buf, y);
            let inside = (text.chars().zip(at)).filter(|&(_, x)| x >= frame.x && x < frame.right());
            inside.map(|(c, _)| c).collect()
        })
        .collect()
}

/// The row of `rows` that holds `text`.
fn row_with<'a>(rows: &'a [String], text: &str) -> &'a str {
    (rows.iter())
        .find(|r| r.contains(text))
        .unwrap_or_else(|| panic!("no row holds {text:?}: {rows:#?}"))
}

fn holds(rows: &[String], text: &str) -> bool {
    rows.iter().any(|r| r.contains(text))
}

/// What the menu calls a file at its new endpoint, at its old one, and the new one against the
/// working file (03 §6.3).
const AT_REVISION: &str = "File at this revision";
const BEFORE: &str = "Version before";
const AGAINST_WORKING: &str = "Diff against the working file";

/// The menu's lines from its first item, in order, `Repository…` the last: the rows inside the
/// frame, its borders off, the blanks between a label and its key one.
fn lines(rows: &[String]) -> Vec<String> {
    (rows.iter())
        .filter(|r| r.starts_with('║'))
        .map(|r| {
            let words = r.trim_matches('║').split_whitespace();
            words.collect::<Vec<_>>().join(" ")
        })
        .filter(|r| !r.is_empty())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// A commit's file row.

/// F10 on a modified file of a commit's details: the file row's own menu — titled with its path,
/// not the commit's — holding "File at this revision" with Shift+F3 at its right, "Version
/// before" and "Diff against the working file"; Enter on the first chooses it, and asks exactly
/// what Shift+F3 on the row asks.
#[test]
fn a_modified_files_menu_opens_the_file_as_shift_f3_does() {
    let mut by_key = merge_on("src/lib.rs");
    let key_asked = by_key.key(Key::F3, Modifiers::SHIFT);
    assert!(
        matches!(&key_asked[..], [GitAction::RevisionFile { file, .. }] if file.path == "src/lib.rs"),
        "{key_asked:?}"
    );
    let mut fx = merge_on("src/lib.rs");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert!(
        rows[0].starts_with('╔') && rows[0].contains(" src/lib.rs "),
        "{rows:#?}"
    );
    assert!(!holds(&rows, "Cherry-pick…"), "not the commit's: {rows:#?}");
    assert_eq!(
        lines(&rows),
        [
            format!("{AT_REVISION} Shift+F3"),
            BEFORE.into(),
            AGAINST_WORKING.into(),
            "Repository…".into()
        ],
        "{rows:#?}"
    );
    assert!(
        row_with(&rows, AT_REVISION).ends_with(" Shift+F3  ║"),
        "{rows:#?}"
    );
    let said = fx.view().status_line().text;
    assert!(said.contains("Menu of src/lib.rs: 3 items"), "{said}");
    let asked = fx.press(Key::Enter);
    assert!(fx.view().menu.is_none(), "chosen, the menu closed");
    assert_eq!(asked, key_asked, "as Shift+F3");
}

/// "Version before" asks for the row's old endpoint: its subject, its group and its file, as
/// Shift+F3 names them for its new one.
#[test]
fn version_before_asks_for_the_old_endpoint() {
    let mut fx = merge_on("b.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    row_with(&rows, BEFORE);
    fx.press(Key::ArrowDown);
    let asked = fx.press(Key::Enter);
    assert!(fx.view().menu.is_none(), "chosen, the menu closed");
    assert_eq!(asked, [renamed_before()]);
}

/// What "Version before" on the merge's renamed `a.txt → b.txt` asks for.
fn renamed_before() -> GitAction {
    GitAction::VersionBefore {
        subject: Subject::Row(RowKey::Commit(oid(9))),
        group: Group::Files,
        file: file('R', "b.txt", Some("a.txt")),
    }
}

/// An endpoint that is none is not offered (03 §6.3): a deleted file has no new one, so no "File
/// at this revision" and nothing at the revision to diff against the working file; an added file
/// has no old one, so no "Version before".
#[test]
fn a_version_that_is_none_is_not_offered() {
    let mut fx = merge_on("old.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert!(holds(&rows, BEFORE), "{rows:#?}");
    assert!(!holds(&rows, AT_REVISION), "deleted: {rows:#?}");
    assert!(!holds(&rows, AGAINST_WORKING), "deleted: {rows:#?}");
    let mut fx = merge_on("new.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert!(holds(&rows, AT_REVISION), "{rows:#?}");
    assert!(holds(&rows, AGAINST_WORKING), "{rows:#?}");
    assert!(!holds(&rows, BEFORE), "added: {rows:#?}");
}

/// "Diff against the working file" (03 §6.3) asks for the row at the revision against the work
/// tree — its subject, its group and its file, as Shift+F3 names them; the integration follows
/// its renames since.
#[test]
fn diff_against_the_working_file_asks_for_the_row() {
    let mut fx = merge_on("b.txt");
    fx.press(Key::F10);
    let lines = lines(&menu_rows(&fx));
    let at = (lines.iter())
        .position(|l| l == AGAINST_WORKING)
        .unwrap_or_else(|| panic!("{lines:#?}"));
    for _ in 0..at {
        fx.press(Key::ArrowDown);
    }
    let asked = fx.press(Key::Enter);
    assert!(fx.view().menu.is_none(), "chosen, the menu closed");
    assert_eq!(
        asked,
        [GitAction::DiffWorking {
            subject: Subject::Row(RowKey::Commit(oid(9))),
            group: Group::Files,
            file: file('R', "b.txt", Some("a.txt")),
        }]
    );
}

/// The uncommitted row's files are already against the work tree or the index: their menu has no
/// "Diff against the working file" (Enter is that diff) — a conflict's neither, whose whole menu
/// is its actions (03 §7.6), its file at this revision (the working file) and `Repository…`.
#[test]
fn an_uncommitted_file_has_no_diff_against_the_working_file() {
    for path in ["s.txt", "u.txt", "n.txt", "c.txt"] {
        let mut fx = uncommitted_on(path);
        fx.press(Key::F10);
        let rows = menu_rows(&fx);
        assert!(holds(&rows, AT_REVISION), "{path}: {rows:#?}");
        assert!(!holds(&rows, AGAINST_WORKING), "{path}: {rows:#?}");
    }
    let mut fx = uncommitted_on("c.txt");
    fx.press(Key::F10);
    assert_eq!(
        lines(&menu_rows(&fx)),
        [
            "Take ours…",
            "Take theirs…",
            "Mark resolved…",
            "Redo the merge of the file…",
            "Edit F4",
            "File at this revision Shift+F3",
            "Repository…",
        ]
    );
}

/// What each line of a file row's menu asks for, on `subject`'s `group` row `file`, in the
/// menu's order.
fn asked_by_lines(subject: &Subject, group: Group, file: &FileRow) -> [GitAction; 3] {
    let (s, g, f) = (subject.clone(), group, file.clone());
    [
        GitAction::RevisionFile {
            subject: s.clone(),
            group: g,
            file: f.clone(),
        },
        GitAction::VersionBefore {
            subject: s.clone(),
            group: g,
            file: f.clone(),
        },
        GitAction::DiffWorking {
            subject: s,
            group: g,
            file: f,
        },
    ]
}

/// A right click on `src/lib.rs` while the pane's bar is on another file: each line of the menu
/// it opens asks for `src/lib.rs`, the whole action as expected — never for the file the bar was
/// on.
#[test]
fn a_right_click_acts_on_the_clicked_row() {
    let want = asked_by_lines(
        &Subject::Row(RowKey::Commit(oid(9))),
        Group::Files,
        &file('M', "src/lib.rs", None),
    );
    for (k, want) in want.into_iter().enumerate() {
        let mut fx = merge_on("new.txt");
        let p = fx
            .drv
            .find_text("M src/lib.rs")
            .expect("the row on screen")
            .center();
        fx.drv.frame(&mut fx.host, right_click(p), Modifiers::NONE);
        fx.idle();
        assert!(fx.view().menu.is_some(), "its menu opened");
        for _ in 0..k {
            fx.press(Key::ArrowDown);
        }
        let asked = fx.press(Key::Enter);
        assert_eq!(asked, [want], "line {k}");
    }
}

// ---------------------------------------------------------------------------------------------
// A stash's file rows, a comparison's, and where the menu falls back.

/// The fixture's stash row (`stash@{0}`, its commit `oid(50)`): where it stands in the graph.
fn stash_row(fx: &Fx) -> usize {
    let key = RowKey::Stash(oid(50));
    (fx.view().rows().iter())
        .position(|r| RowKey::of(r) == key)
        .expect("the stash row")
}

/// The stash's details: a tracked change and an untracked file (its third parent, `?`).
fn stash_details() -> Details {
    let group = |group, files| FileGroup { group, files };
    Details {
        subject: Subject::Row(RowKey::Stash(oid(50))),
        summary: None,
        contains: None,
        groups: vec![
            group(Group::Files, vec![file('M', "a.txt", None)]),
            group(Group::Untracked, vec![file('?', "u.txt", None)]),
        ],
        error: None,
    }
}

/// A stash's tracked file offers its diff against the working file; its untracked file does not:
/// `<s>^3` holds untracked files alone, and git's diff against the work tree never sees one, so
/// the file would read as deleted, or a tracked look-alike be followed as its rename (03 §6.3).
#[test]
fn a_stashs_untracked_file_has_no_diff_against_the_working_file() {
    let row = stash_row(&Fx::new(1000.0, 700.0, fixture_view()));
    let mut fx = pane_on(super::tests_s3::repo(), row, stash_details(), "a.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert_eq!(
        lines(&rows),
        [
            format!("{AT_REVISION} Shift+F3"),
            BEFORE.into(),
            AGAINST_WORKING.into(),
            "Repository…".into()
        ],
        "the tracked file: {rows:#?}"
    );
    let mut fx = pane_on(super::tests_s3::repo(), row, stash_details(), "u.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert_eq!(
        lines(&rows),
        [format!("{AT_REVISION} Shift+F3"), "Repository…".into()],
        "the untracked file: {rows:#?}"
    );
}

/// The pane of a comparison: `marked` marked (Space), the bar on `bar`, F3; its details are
/// `groups` for the subject F3 asked for, the pane's bar on `path`.
fn compare_on(marked: usize, bar: usize, groups: Vec<FileGroup>, path: &str) -> (Fx, Subject) {
    let mut fx = Fx::new(1000.0, 700.0, fixture_view());
    fx.view_mut().set_repo(super::tests_s3::repo());
    fx.idle();
    for _ in 0..marked {
        fx.press(Key::ArrowDown);
    }
    fx.press(Key::Space);
    for _ in 0..12 {
        let key = fx.bar();
        let at = (fx.view().rows().iter())
            .position(|r| RowKey::of(r) == key)
            .expect("the bar's row");
        match at.cmp(&bar) {
            std::cmp::Ordering::Greater => fx.press(Key::ArrowUp),
            std::cmp::Ordering::Less => fx.press(Key::ArrowDown),
            std::cmp::Ordering::Equal => break,
        };
    }
    let asked = fx.press(Key::F3);
    let [GitAction::Details(subject @ Subject::Compare { .. })] = &asked[..] else {
        panic!("a comparison: {asked:?}");
    };
    let subject = subject.clone();
    fx.view_mut().set_details(Details {
        subject: subject.clone(),
        summary: None,
        contains: None,
        groups,
        error: None,
    });
    fx.idle();
    for _ in 0..12 {
        if fx.view().pane_file().map(|f| f.path.as_str()) == Some(path) {
            return (fx, subject);
        }
        fx.press(Key::ArrowDown);
    }
    panic!("{path} not reached in the pane");
}

/// A comparison of two commits (03 §6.4): its new endpoint is `to`'s tree, a revision — its file
/// row offers all three lines, each asking for the comparison's row. With the uncommitted row as
/// one end its new endpoint is the work tree (`Subject::at_a_revision`'s Compare arm): no diff
/// against the working file, which Enter already is.
#[test]
fn a_comparisons_file_rows() {
    let files = vec![FileGroup {
        group: Group::Files,
        files: vec![file('M', "src/lib.rs", None)],
    }];
    let (mut fx, subject) = compare_on(2, 1, files.clone(), "src/lib.rs");
    assert!(
        matches!(
            &subject,
            Subject::Compare {
                from: RowKey::Commit(_),
                to: RowKey::Commit(_)
            }
        ),
        "{subject:?}"
    );
    assert!(subject.at_a_revision());
    fx.press(Key::F10);
    assert_eq!(
        lines(&menu_rows(&fx)),
        [
            format!("{AT_REVISION} Shift+F3"),
            BEFORE.into(),
            AGAINST_WORKING.into(),
            "Repository…".into()
        ]
    );
    let want = asked_by_lines(&subject, Group::Files, &file('M', "src/lib.rs", None));
    for (k, want) in want.into_iter().enumerate() {
        let (mut fx, _) = compare_on(2, 1, files.clone(), "src/lib.rs");
        fx.press(Key::F10);
        for _ in 0..k {
            fx.press(Key::ArrowDown);
        }
        assert_eq!(fx.press(Key::Enter), [want], "line {k}");
    }
    let (mut fx, subject) = compare_on(0, 1, files, "src/lib.rs");
    assert!(
        matches!(
            &subject,
            Subject::Compare {
                to: RowKey::Uncommitted,
                ..
            } | Subject::Compare {
                from: RowKey::Uncommitted,
                ..
            }
        ),
        "{subject:?}"
    );
    assert!(!subject.at_a_revision());
    fx.press(Key::F10);
    assert_eq!(
        lines(&menu_rows(&fx)),
        [
            format!("{AT_REVISION} Shift+F3"),
            BEFORE.into(),
            "Repository…".into()
        ]
    );
}

/// Where a file row offers no line — a name that is not UTF-8, which names nothing; an
/// untracked folder's row, which is no file — F10 is the menu it was before: the bar's commit's
/// for a commit's row, the folder's actions alone for the uncommitted row's (03 §6.3).
#[test]
fn a_row_with_no_line_falls_back_to_its_menu_before() {
    let mut details = merge_details();
    details.groups[0].files.push(FileRow {
        letter: 'M',
        path: "bad\u{FFFD}.txt".into(),
        old_path: None,
        lines: None,
        lossy: true,
    });
    let mut fx = pane_on(super::tests_s3::repo(), 1, details, "bad\u{FFFD}.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert!(holds(&rows, "Cherry-pick…"), "the commit's: {rows:#?}");
    assert!(!holds(&rows, AT_REVISION), "{rows:#?}");
    let mut repo = dirty();
    repo.status.entries.push(StatusEntry {
        path: "dir/".into(),
        old_path: None,
        state: StatusState::Untracked,
        lossy: false,
    });
    let mut details = uncommitted_details();
    details.groups[3].files.insert(0, file('?', "dir/", None));
    let mut fx = pane_on(repo, 0, details, "dir/");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    let lines = lines(&rows);
    assert!(lines.iter().any(|l| l.starts_with("Stage")), "{rows:#?}");
    assert!(
        !holds(&rows, AT_REVISION) && !holds(&rows, BEFORE) && !holds(&rows, AGAINST_WORKING),
        "{rows:#?}"
    );
}

/// A press and a release of the secondary button at `p`, as one pass's events.
fn right_click(p: egui::Pos2) -> Vec<egui::Event> {
    let at = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(p), at(true), at(false)]
}

/// 03 §9.2 ("right click, Shift+F10: the menu of the object clicked"): a right click on a file
/// row of the pane — the keyboard in the graph, the pane's bar on another file — puts the pane's
/// bar on it with the keyboard, and opens that row's menu, as F10 there does.
#[test]
fn a_right_click_on_a_pane_file_row_opens_its_menu() {
    let mut by_f10 = merge_on("src/lib.rs");
    by_f10.press(Key::F10);
    let f10_rows = menu_rows(&by_f10);
    let mut fx = merge_on("new.txt");
    fx.press(Key::Escape);
    assert!(fx.view().pane_row().is_none(), "the keyboard in the graph");
    let p = fx
        .drv
        .find_text("M src/lib.rs")
        .expect("the row on screen")
        .center();
    fx.drv.frame(&mut fx.host, right_click(p), Modifiers::NONE);
    fx.idle();
    assert!(fx.view().menu.is_some(), "its menu opened");
    assert_eq!(
        fx.view().pane_file().map(|f| f.path.as_str()),
        Some("src/lib.rs"),
        "the pane's bar on it"
    );
    assert_eq!(menu_rows(&fx), f10_rows, "F10's menu, cell for cell");
    // A right click on a line of the summary is no file's: no menu.
    let mut fx = merge_on("new.txt");
    let p = fx
        .drv
        .find_text("Ann <ann@example.com>")
        .expect("the author on screen")
        .center();
    fx.drv.frame(&mut fx.host, right_click(p), Modifiers::NONE);
    fx.idle();
    assert!(fx.view().menu.is_none(), "no menu on the summary");
}

/// F10 with the keyboard back in the graph is still the commit's menu, and the F-keys on a file
/// row still act on the bar's commit: only the menu of the pane's file row is the file's.
#[test]
fn the_graphs_menu_and_the_f_keys_are_the_commits_still() {
    let mut fx = merge_on("src/lib.rs");
    fx.press(Key::Escape);
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert!(holds(&rows, "Cherry-pick…"), "{rows:#?}");
    assert!(!holds(&rows, AT_REVISION), "{rows:#?}");
    let mut fx = merge_on("src/lib.rs");
    let asked = fx.press(Key::F5);
    let draft = fx.view().draft().map(crate::git::actions::Action::id);
    assert!(
        draft == Some(ActionId::Pick)
            || asked.iter().any(|a| matches!(
                a,
                GitAction::Open {
                    id: ActionId::Pick,
                    ..
                }
            )),
        "F5 picks the bar's commit: {asked:?} {draft:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// The uncommitted row's file rows.

/// The uncommitted row's file keeps its actions (03 §7.6) and holds its versions after them: a
/// staged file's new endpoint is the index, its old one HEAD's; "File at this revision" asks
/// what Shift+F3 asks.
#[test]
fn an_uncommitted_files_menu_holds_its_versions_after_its_actions() {
    let mut by_key = uncommitted_on("s.txt");
    let key_asked = by_key.key(Key::F3, Modifiers::SHIFT);
    assert!(
        matches!(
            &key_asked[..],
            [GitAction::RevisionFile {
                group: Group::Staged,
                ..
            }]
        ),
        "{key_asked:?}"
    );
    let mut fx = uncommitted_on("s.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    let lines = lines(&rows);
    let at = |text: &str| {
        (lines.iter())
            .position(|l| l.starts_with(text))
            .unwrap_or_else(|| panic!("no {text:?}: {lines:#?}"))
    };
    assert_eq!(at("Unstage"), 0, "its actions first: {lines:#?}");
    assert!(at("Edit") < at(AT_REVISION), "{lines:#?}");
    assert_eq!(at(BEFORE), at(AT_REVISION) + 1, "{lines:#?}");
    assert_eq!(at("Repository…"), lines.len() - 1, "{lines:#?}");
    let n = lines.len() - 1;
    let said = fx.view().status_line().text;
    assert!(
        said.contains(&format!("Menu of s.txt: {n} items")),
        "{said}"
    );
    for _ in 0..at(AT_REVISION) {
        fx.press(Key::ArrowDown);
    }
    let asked = fx.press(Key::Enter);
    assert_eq!(asked, key_asked, "as Shift+F3");
}

/// The uncommitted row's untracked file has no old endpoint, and a conflict's old one would be
/// the index, which holds its stages and no stage 0: neither offers "Version before"; both
/// offer the working file, as Shift+F3 opens it.
#[test]
fn untracked_and_conflicted_files_have_no_version_before() {
    for path in ["n.txt", "c.txt"] {
        let mut fx = uncommitted_on(path);
        fx.press(Key::F10);
        let rows = menu_rows(&fx);
        assert!(holds(&rows, AT_REVISION), "{path}: {rows:#?}");
        assert!(!holds(&rows, BEFORE), "{path}: {rows:#?}");
    }
    let mut fx = uncommitted_on("u.txt");
    fx.press(Key::F10);
    let rows = menu_rows(&fx);
    assert!(
        holds(&rows, AT_REVISION) && holds(&rows, BEFORE),
        "{rows:#?}"
    );
}

/// A refresh while the menu is up can move the pane's bar — `u.txt` staged meanwhile, its row
/// gone from `Not staged`, the bar left on another file — but not the menu's lines: a version
/// chosen opens the row the menu showed, never the one the bar is on now.
#[test]
fn a_version_opens_the_row_the_menu_showed() {
    let shown = (
        Subject::Row(RowKey::Uncommitted),
        Group::NotStaged,
        file('M', "u.txt", None),
    );
    for (version, down) in [(AT_REVISION, 0), (BEFORE, 1)] {
        let mut fx = uncommitted_on("u.txt");
        assert_eq!(fx.view().pane_row(), Some(shown.clone()));
        fx.press(Key::F10);
        let lines = lines(&menu_rows(&fx));
        let at = (lines.iter())
            .position(|l| l.starts_with(AT_REVISION))
            .unwrap_or_else(|| panic!("{lines:#?}"));
        let group = |group, files| FileGroup { group, files };
        let mut d = uncommitted_details();
        d.groups = vec![
            group(Group::Conflicts, vec![file('U', "c.txt", None)]),
            group(
                Group::Staged,
                vec![
                    file('M', "s.txt", None),
                    file('M', "u.txt", None),
                    file('A', "w.txt", None),
                ],
            ),
            group(Group::Untracked, vec![file('?', "n.txt", None)]),
        ];
        fx.view_mut().set_details(d);
        fx.idle();
        assert!(fx.view().menu.is_some(), "the menu stays");
        let now = fx.view().pane_row();
        assert!(
            now.is_some() && now != Some(shown.clone()),
            "the bar moved: {now:?}"
        );
        for _ in 0..at + down {
            fx.press(Key::ArrowDown);
        }
        let asked = fx.press(Key::Enter);
        let (subject, group, file) = shown.clone();
        let want = match version {
            AT_REVISION => GitAction::RevisionFile {
                subject,
                group,
                file,
            },
            _ => GitAction::VersionBefore {
                subject,
                group,
                file,
            },
        };
        assert_eq!(asked, [want], "{version}");
    }
}

/// The same on a commit's file row, each of its three lines: details delivered again while the
/// menu is up, `src/lib.rs` gone from them (a test's, as a refresh's), leave the pane's bar on
/// another file — every line still asks for `src/lib.rs`, the row the menu showed.
#[test]
fn every_line_opens_the_commits_row_the_menu_showed() {
    let want = asked_by_lines(
        &Subject::Row(RowKey::Commit(oid(9))),
        Group::Files,
        &file('M', "src/lib.rs", None),
    );
    for (k, want) in want.into_iter().enumerate() {
        let mut fx = merge_on("src/lib.rs");
        fx.press(Key::F10);
        let mut d = merge_details();
        d.groups[0].files.retain(|f| f.path != "src/lib.rs");
        fx.view_mut().set_details(d);
        fx.idle();
        assert!(fx.view().menu.is_some(), "the menu stays");
        let now = fx.view().pane_file().map(|f| f.path.clone());
        assert!(
            now.is_some() && now.as_deref() != Some("src/lib.rs"),
            "the bar moved: {now:?}"
        );
        for _ in 0..k {
            fx.press(Key::ArrowDown);
        }
        assert_eq!(fx.press(Key::Enter), [want], "line {k}");
    }
}

// ---------------------------------------------------------------------------------------------
// The terminal's legacy encoding (10 §9, T17): no Shift+F3 reaches the panel.

mod legacy {
    use super::*;
    use crate::gui::term;
    use crate::gui::Window;
    use crossterm::event::{Event as CEvent, KeyCode, KeyEvent, KeyModifiers};
    use std::collections::VecDeque;

    /// A terminal without the kitty protocol that sends its bursts one at a time, once the
    /// backend has asked three times since the last (its passes done and printed), then ends
    /// the run (X4-menu's `on_screen::Bursts`).
    struct Bursts {
        bursts: VecDeque<Vec<CEvent>>,
        now: VecDeque<CEvent>,
        asked: usize,
    }

    impl term::Tty for Bursts {
        fn raw(&mut self, _on: bool) -> std::io::Result<()> {
            Ok(())
        }
        fn size(&mut self) -> std::io::Result<(u16, u16)> {
            Ok((100, 30))
        }
        fn probe(&mut self) -> term::Probed {
            term::Probed {
                kitty: false,
                ambiguous: false,
                ..Default::default()
            }
        }
        fn drop_input(&mut self) {}
        fn next(&mut self, _wait: std::time::Duration) -> std::io::Result<Option<CEvent>> {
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
            (self.bursts.is_empty() && self.now.is_empty() && self.asked >= 3)
                .then_some(libc::SIGTERM)
        }
    }

    struct InTerminal(Host);

    impl Window for InTerminal {
        fn ui(&mut self, ui: &mut egui::Ui) {
            self.0.ui(ui);
        }

        fn ready(&self) -> bool {
            true
        }
    }

    fn press(code: KeyCode) -> CEvent {
        CEvent::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    /// `fx`'s panel run in a legacy terminal over `bursts`: what it asked for.
    fn run(fx: Fx, bursts: Vec<Vec<CEvent>>) -> Vec<GitAction> {
        let mut all = vec![vec![CEvent::FocusGained], vec![CEvent::FocusGained]];
        all.extend(bursts);
        let tty = Bursts {
            bursts: all.into(),
            now: VecDeque::new(),
            asked: 0,
        };
        let ctx = egui::Context::default();
        chrome::install(&ctx);
        let mut b = term::Backend::new(tty, std::io::sink(), ctx, true);
        let mut host = fx.host;
        host.actions.clear();
        let mut win = InTerminal(host);
        let mut no_switch =
            |_: &mut term::Backend<Bursts, std::io::Sink>| panic!("no switch in this test");
        let end = b.run(&mut win, &mut no_switch).expect("the run");
        assert_eq!(end, term::End::Signal(libc::SIGTERM));
        win.0.actions
    }

    /// 10 T17: in a terminal whose legacy encoding cannot send Shift+F3, F10 on a commit's file
    /// row then Enter opens the file at its revision — what Shift+F3 asks in a window — F10, ↓,
    /// Enter its version before, and F10, ↓, ↓, Enter its diff against the working file. The
    /// stand-in terminal hands the backend decoded events, so this proves the route through the
    /// menu with no Shift+F3; that a legacy terminal loses Shift+F3 is 10 §9's spike (crossterm
    /// reads `CSI 1;2R` as a cursor report), not this test's.
    #[test]
    fn f10_then_enter_opens_the_file_at_its_revision_without_shift_f3() {
        let mut by_key = merge_on("src/lib.rs");
        let key_asked = by_key.key(Key::F3, Modifiers::SHIFT);
        let asked = run(
            merge_on("src/lib.rs"),
            vec![vec![press(KeyCode::F(10))], vec![press(KeyCode::Enter)]],
        );
        assert_eq!(asked, key_asked);
        let asked = run(
            merge_on("b.txt"),
            vec![
                vec![press(KeyCode::F(10))],
                vec![press(KeyCode::Down)],
                vec![press(KeyCode::Enter)],
            ],
        );
        assert_eq!(asked, [renamed_before()]);
        let asked = run(
            merge_on("b.txt"),
            vec![
                vec![press(KeyCode::F(10))],
                vec![press(KeyCode::Down)],
                vec![press(KeyCode::Down)],
                vec![press(KeyCode::Enter)],
            ],
        );
        let [_, _, against] = asked_by_lines(
            &Subject::Row(RowKey::Commit(oid(9))),
            Group::Files,
            &file('R', "b.txt", Some("a.txt")),
        );
        assert_eq!(asked, [against]);
    }
}
